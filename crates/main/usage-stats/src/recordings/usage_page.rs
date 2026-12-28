//! The usage page: its buckets, its sums, and the whole answer.

use std::cell::RefCell;
use std::collections::HashMap;
use std::error::Error;
use std::rc::Rc;

use jiff::tz::TimeZone;
use kangentic_shared_types::{
    LiveSessionRow, Number, SubagentUsageTotals, UsageCustomWindow, UsageDayDrill, UsageStatsScope,
    UsageTimePeriod,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::load;
use crate::{
    BackgroundCallGroupRow, ChartBucketKind, DesignAgentGroupRow, GroupedTurnUsageRow,
    RepresentedSums, UsageCostGroupRow, UsageProject, UsageReadError, UsageReader, UsageRollupRow,
    UsageStatsError, UsageStatsHost, UsageStatsRequest, UsageStatsService, UsageWindow,
    UsageWindowTotals, bucket_start_for, build_agent_breakdown, build_bucket_starts,
    build_effort_breakdown, build_model_breakdown, compute_kpis, fold_background_usage,
    fold_cost_series, fold_design_agent_usage, fold_token_model_series, fold_token_series,
    merge_subagent_totals, merge_usage_totals, next_bucket_start, resolve_all_time_bucket_kinds,
    resolve_bucketing, resolve_previous_window,
};
use kangentic_activity_tracking::ActivityTotals;

const ZONES: [(&str, &str); 6] = [
    ("utc", "UTC"),
    ("new-york", "America/New_York"),
    ("kolkata", "Asia/Kolkata"),
    ("lord-howe", "Australia/Lord_Howe"),
    ("santiago", "America/Santiago"),
    ("kathmandu", "Asia/Kathmandu"),
];

fn zone(name: &str) -> TimeZone {
    TimeZone::get(name).unwrap()
}

/// Runs `check` on every case of a recording that was made in each zone.
fn in_zones(fixture: &str, check: impl Fn(&kangentic_port_fixtures::Case, &TimeZone)) {
    for (label, name) in ZONES {
        for case in load(&format!("{fixture}-{label}")) {
            check(&case, &zone(name));
        }
    }
}

#[test]
fn a_period_has_a_start_and_buckets() {
    in_zones("bucketing", |case, zone| {
        case.assert_result(&resolve_bucketing(case.argument(1), case.argument(0), zone));
    });
}

#[test]
fn a_window_follows_another() {
    in_zones("previous-window", |case, zone| {
        let previous =
            resolve_previous_window(case.argument(0), case.argument(1), case.argument(2), zone);
        // The original has these in another order.
        case.assert_result(&previous.map(|window| {
            window.map(|window| {
                json!({
                    "sinceIso": window.since_iso, "untilIso": window.until_iso,
                    "sinceMs": window.since_ms, "untilMs": window.until_ms,
                })
            })
        }));
    });
}

#[test]
fn buckets_follow_the_local_clock() {
    in_zones("bucket-times", |case, zone| {
        let kind: ChartBucketKind = case.argument(1);
        let start = bucket_start_for(case.argument(0), kind, zone);
        case.assert_returns(&[start, next_bucket_start(start, kind, zone)]);
    });
    in_zones("bucket-starts", |case, zone| {
        let kind: ChartBucketKind = case.argument(2);
        case.assert_returns(&build_bucket_starts(
            case.argument(0),
            case.argument(1),
            kind,
            zone,
        ));
    });
    for case in load("all-time-buckets") {
        case.assert_returns(&resolve_all_time_bucket_kinds(
            case.argument(0),
            case.argument(1),
        ));
    }
}

#[test]
fn rows_fall_into_buckets() {
    let zone = zone("America/New_York");
    for case in load("usage-series") {
        let turns: Vec<GroupedTurnUsageRow> = case.argument(0);
        let costs: Vec<UsageCostGroupRow> = case.argument(1);
        let kind: ChartBucketKind = case.argument(4);
        let starts = build_bucket_starts(case.argument(2), case.argument(3), kind, &zone);
        case.assert_returns(&(
            fold_token_series(&turns, &starts, kind, &zone),
            fold_cost_series(&costs, &starts, kind, &zone),
            fold_token_model_series(&turns, &starts, kind, &zone),
        ));
    }
}

#[test]
fn projects_add_up() {
    for case in load("usage-window-totals") {
        let totals: Vec<UsageWindowTotals> = case.argument(0);
        case.assert_returns(&merge_usage_totals(&totals));
    }
    for case in load("usage-kpis") {
        let turns: Vec<GroupedTurnUsageRow> = case.argument(1);
        let subagents: Vec<SubagentUsageTotals> = case.argument(3);
        case.assert_returns(&compute_kpis(
            &case.argument(0),
            &turns,
            case.argument(2),
            &subagents,
            case.argument(4),
        ));
    }
    for case in load("subagent-totals") {
        let projects: Vec<Vec<SubagentUsageTotals>> = case.argument(0);
        case.assert_returns(&merge_subagent_totals(&projects));
    }
}

#[test]
fn usage_is_broken_down() {
    for case in load("usage-breakdowns") {
        let rows: Vec<UsageRollupRow> = case.argument(0);
        case.assert_returns(&(
            build_model_breakdown(&rows),
            build_agent_breakdown(&rows),
            build_effort_breakdown(&rows),
        ));
    }
    for case in load("background-usage") {
        let rows: Vec<BackgroundCallGroupRow> = case.argument(0);
        case.assert_returns(&fold_background_usage(&rows, &zone("America/New_York")));
    }
    for case in load("design-agent-usage") {
        let rows: Vec<DesignAgentGroupRow> = case.argument(0);
        case.assert_returns(&fold_design_agent_usage(&rows));
    }
}

#[derive(Clone, Deserialize)]
struct Failure {
    read: String,
    call: usize,
    unavailable: bool,
}

/// One project's canned rows. Each read has a list of answers and gives the next one at each call.
#[derive(Clone, Deserialize)]
struct Project {
    id: String,
    name: String,
    #[serde(default)]
    missing: bool,
    fails: Option<Failure>,
    answers: HashMap<String, Vec<Value>>,
}

struct FakeReader {
    project: Project,
    made: RefCell<HashMap<String, usize>>,
    calls: Rc<RefCell<Vec<Value>>>,
}

impl FakeReader {
    fn answer<Answer: DeserializeOwned>(
        &self,
        read: &str,
        values: Value,
    ) -> Result<Answer, UsageReadError> {
        self.calls
            .borrow_mut()
            .push(json!([self.project.id, read, values]));
        let mut made = self.made.borrow_mut();
        let made = made.entry(read.to_owned()).or_default();
        let call = *made;
        *made += 1;
        if let Some(failure) = self.project.fails.as_ref()
            && failure.read == read
            && failure.call == call
        {
            return Err(if failure.unavailable {
                UsageReadError::WorkerUnavailable("gone".to_owned())
            } else {
                UsageReadError::Failed("locked".into())
            });
        }
        let answer = self
            .project
            .answers
            .get(read)
            .and_then(|answers| answers.get(call));
        Ok(serde_json::from_value(answer.cloned().unwrap_or_default()).unwrap())
    }
}

impl UsageReader for FakeReader {
    async fn usage_totals(
        &self,
        window: &UsageWindow,
    ) -> Result<UsageWindowTotals, UsageReadError> {
        self.answer(
            "getUsageTotals",
            json!([window.since_iso, window.until_iso]),
        )
    }

    async fn usage_rollup(
        &self,
        window: &UsageWindow,
    ) -> Result<Vec<UsageRollupRow>, UsageReadError> {
        let values = json!([
            window.since_iso,
            window.until_iso,
            window.since_ms,
            window.until_ms
        ]);
        self.answer("listUsageRollup", values)
    }

    async fn usage_cost_groups(
        &self,
        window: &UsageWindow,
        group_ms: f64,
    ) -> Result<Vec<UsageCostGroupRow>, UsageReadError> {
        let values = json!([window.since_iso, window.until_iso, group_ms]);
        self.answer("listUsageCostGroups", values)
    }

    async fn turn_groups(
        &self,
        window: &UsageWindow,
        group_ms: f64,
    ) -> Result<Vec<GroupedTurnUsageRow>, UsageReadError> {
        let values = json!([
            window.since_ms,
            group_ms,
            window.until_ms,
            window.since_iso,
            window.until_iso
        ]);
        self.answer("listTurnGroups", values)
    }

    async fn count_sessions_represented(
        &self,
        window: &UsageWindow,
        session_record_ids: &[String],
    ) -> Result<Number, UsageReadError> {
        let values = json!([window.since_iso, window.until_iso, session_record_ids]);
        self.answer("countSessionsRepresented", values)
    }

    async fn sum_sessions_represented(
        &self,
        window: &UsageWindow,
        session_record_ids: &[String],
    ) -> Result<RepresentedSums, UsageReadError> {
        let values = json!([window.since_iso, window.until_iso, session_record_ids]);
        self.answer("sumSessionsRepresented", values)
    }

    async fn subagent_totals(
        &self,
        window: &UsageWindow,
    ) -> Result<Vec<SubagentUsageTotals>, UsageReadError> {
        self.answer(
            "listSubagentTotals",
            json!([window.since_ms, window.until_ms]),
        )
    }

    async fn earliest_turn_ms(&self) -> Result<Option<Number>, UsageReadError> {
        self.answer("getEarliestTurnMs", json!([]))
    }

    async fn activity_totals(
        &self,
        window: &UsageWindow,
    ) -> Result<ActivityTotals, UsageReadError> {
        self.answer(
            "getActivityTotals",
            json!([window.since_ms, window.until_ms]),
        )
    }

    async fn background_call_groups(
        &self,
        window: &UsageWindow,
        group_ms: f64,
    ) -> Result<Vec<BackgroundCallGroupRow>, UsageReadError> {
        let values = json!([window.since_iso, window.until_iso, group_ms]);
        self.answer("listBackgroundCallGroups", values)
    }

    async fn design_agent_groups(
        &self,
        window: &UsageWindow,
    ) -> Result<Vec<DesignAgentGroupRow>, UsageReadError> {
        let values = json!([
            window.since_iso,
            window.until_iso,
            window.since_ms,
            window.until_ms
        ]);
        self.answer("listDesignAgentGroups", values)
    }
}

struct FakeHost {
    now_ms: f64,
    projects: Vec<Project>,
    calls: Rc<RefCell<Vec<Value>>>,
}

impl UsageStatsHost for FakeHost {
    type Reader = FakeReader;

    fn open_reader(&self, project_id: &str) -> Result<FakeReader, UsageReadError> {
        let project = self
            .projects
            .iter()
            .find(|project| project.id == project_id);
        let reader = FakeReader {
            project: project.unwrap().clone(),
            made: RefCell::default(),
            calls: self.calls.clone(),
        };
        reader.answer::<Value>("open", json!([]))?;
        Ok(reader)
    }

    fn projects(&self) -> Result<Vec<UsageProject>, Box<dyn Error + Send + Sync>> {
        if self.projects.is_empty() {
            return Err("no list".into());
        }
        let projects = self.projects.iter().map(|project| UsageProject {
            id: project.id.clone(),
            name: project.name.clone(),
        });
        Ok(projects.collect())
    }

    fn project_db_exists(&self, project_id: &str) -> bool {
        let project = self
            .projects
            .iter()
            .find(|project| project.id == project_id);
        !project.is_some_and(|project| project.missing)
    }

    fn reports_subagent_usage(&self, agent: &str) -> bool {
        agent == "claude"
    }

    fn now_ms(&self) -> f64 {
        self.now_ms
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageRequest {
    scope: UsageStatsScope,
    period: UsageTimePeriod,
    drill: Option<UsageDayDrill>,
    custom_window: Option<UsageCustomWindow>,
    live_sessions: Vec<LiveSessionRow>,
}

impl From<PageRequest> for UsageStatsRequest {
    fn from(page: PageRequest) -> Self {
        Self {
            scope: page.scope,
            period: page.period,
            drill: page.drill,
            custom_window: page.custom_window,
            live_sessions: page.live_sessions,
        }
    }
}

fn run<Answer>(work: impl Future<Output = Answer>) -> Answer {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    runtime.block_on(work)
}

#[test]
fn the_page_answers_for_one_project_and_for_all() {
    for (label, name) in &ZONES[..2] {
        for case in load(&format!("usage-page-{label}")) {
            let calls = Rc::default();
            let host = FakeHost {
                now_ms: case.argument(0),
                projects: case.argument(1),
                calls: Rc::clone(&calls),
            };
            let request: PageRequest = case.argument(2);
            let service = UsageStatsService::new(host, zone(name));
            let stats = run(service.dashboard_stats(&request.into())).unwrap();
            case.assert_returns(&(stats, calls.borrow().clone()));
        }
    }
}

#[test]
fn the_page_fails_without_a_list_of_projects_or_with_a_time_that_is_none() {
    let host = FakeHost {
        now_ms: 0.0,
        projects: Vec::new(),
        calls: Rc::default(),
    };
    let service = UsageStatsService::new(host, TimeZone::UTC);
    let mut request = UsageStatsRequest {
        scope: UsageStatsScope::All,
        period: UsageTimePeriod::All,
        drill: None,
        custom_window: None,
        live_sessions: Vec::new(),
    };
    let failure = run(service.dashboard_stats(&request)).unwrap_err();
    assert!(matches!(failure, UsageStatsError::Projects(_)));
    request.drill = Some(UsageDayDrill {
        day_start_ms: 9e15.into(),
    });
    let failure = run(service.dashboard_stats(&request)).unwrap_err();
    assert_eq!(failure.to_string(), "Invalid time value");
}
