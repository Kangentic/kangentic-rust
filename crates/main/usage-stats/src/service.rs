//! The usage page: everything it shows for one project, or for all of them.

use std::error::Error;

use indexmap::IndexMap;
use jiff::tz::TimeZone;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    LiveSessionRow, Number, ProjectUsageSummary, SubagentUsageTotals, UsageCustomWindow,
    UsageDashboardStats, UsageDashboardStatsLiveLedgerBaseline, UsageDashboardStatsSkippedProject,
    UsageDayDrill, UsageStatsScope, UsageTimePeriod,
};

use super::background_usage::fold_background_usage;
use super::bucketing::{
    BucketKinds, COST_GROUP_MS, ChartBucketKind, TURN_GROUP_MS, add_activity_totals,
    bounded_window, bucket_start_for, build_agent_breakdown, build_bucket_starts,
    build_effort_breakdown, build_model_breakdown, compute_kpis, fold_cost_series,
    fold_token_model_series, fold_token_series, merge_subagent_totals, merge_usage_totals,
    resolve_all_time_bucket_kinds, resolve_bucketing, resolve_previous_window,
};
use super::design_agent_usage::fold_design_agent_usage;
use super::project_usage_reader::{
    BackgroundCallGroupRow, DesignAgentGroupRow, GroupedTurnUsageRow, UsageCostGroupRow,
    UsageReadError, UsageReader, UsageRollupRow, UsageWindow, UsageWindowTotals,
};
use kangentic_activity_tracking::ActivityTotals;
use kangentic_activity_tracking::local_time::{InvalidTime, LocalTime, parse_date};

/// A project in the list of all of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageProject {
    pub id: String,
    pub name: String,
}

/// What the usage page needs of the rest of the app.
pub trait UsageStatsHost {
    type Reader: UsageReader;

    /// # Errors
    /// When the project's database cannot be opened.
    fn open_reader(&self, project_id: &str) -> Result<Self::Reader, UsageReadError>;

    /// # Errors
    /// When the list cannot be read.
    fn projects(&self) -> Result<Vec<UsageProject>, Box<dyn Error + Send + Sync>>;

    /// Whether the project's database file is there. Opening a missing one would make it.
    fn project_db_exists(&self, project_id: &str) -> bool;

    /// Whether the app can read what this agent's subagents used.
    fn reports_subagent_usage(&self, agent: &str) -> bool;

    fn now_ms(&self) -> f64;
}

#[derive(Debug, thiserror::Error)]
pub enum UsageStatsError {
    #[error(transparent)]
    Time(#[from] InvalidTime),
    #[error(transparent)]
    Projects(Box<dyn Error + Send + Sync>),
}

/// What the usage page asks for. A day wins over a window, and a window over the period.
#[derive(Debug, Clone, PartialEq)]
pub struct UsageStatsRequest {
    pub scope: UsageStatsScope,
    pub period: UsageTimePeriod,
    pub drill: Option<UsageDayDrill>,
    pub custom_window: Option<UsageCustomWindow>,
    /// The sessions that run now, which the ledger may not count yet.
    pub live_sessions: Vec<LiveSessionRow>,
}

/// The reads of one window.
struct WindowReads {
    totals: UsageWindowTotals,
    turn_groups: Vec<GroupedTurnUsageRow>,
    subagent_totals: Vec<SubagentUsageTotals>,
    activity: ActivityTotals,
}

/// All reads of one project. None counts until each has answered, so a project is in the figures whole or
/// not at all.
struct ProjectReads {
    current: WindowReads,
    rollup: Vec<UsageRollupRow>,
    cost_groups: Vec<UsageCostGroupRow>,
    background_groups: Vec<BackgroundCallGroupRow>,
    design_agent_groups: Vec<DesignAgentGroupRow>,
    earliest_turn_ms: Option<Number>,
    previous: Option<WindowReads>,
    /// The running sessions the ledger does not count.
    live_count: Number,
    /// What the ledger already holds for the running ones.
    live_baseline_cost_usd: Number,
}

/// One window over several projects.
#[derive(Default)]
struct WindowSums {
    totals: Vec<UsageWindowTotals>,
    turn_groups: Vec<GroupedTurnUsageRow>,
    subagent_totals: Vec<Vec<SubagentUsageTotals>>,
    activity: ActivityTotals,
}

impl WindowSums {
    fn add(&mut self, reads: WindowReads) {
        self.totals.push(reads.totals);
        self.turn_groups.extend(reads.turn_groups);
        self.subagent_totals.push(reads.subagent_totals);
        add_activity_totals(&mut self.activity, reads.activity);
    }
}

#[derive(Default)]
struct AllProjects {
    current: WindowSums,
    previous: WindowSums,
    rollup: Vec<UsageRollupRow>,
    cost_groups: Vec<UsageCostGroupRow>,
    background_groups: Vec<BackgroundCallGroupRow>,
    design_agent_groups: Vec<DesignAgentGroupRow>,
    earliest_turn_ms: Option<Number>,
    live_count: Number,
    live_baseline_cost_usd: Number,
    summaries: Vec<ProjectUsageSummary>,
    skipped: Vec<UsageDashboardStatsSkippedProject>,
    index_restarting: bool,
}

impl AllProjects {
    fn add(&mut self, reads: ProjectReads) {
        self.current.add(reads.current);
        if let Some(previous) = reads.previous {
            self.previous.add(previous);
        }
        self.rollup.extend(reads.rollup);
        self.cost_groups.extend(reads.cost_groups);
        self.background_groups.extend(reads.background_groups);
        self.design_agent_groups.extend(reads.design_agent_groups);
        if let Some(earliest) = reads.earliest_turn_ms
            && self.earliest_turn_ms.is_none_or(|known| earliest < known)
        {
            self.earliest_turn_ms = Some(earliest);
        }
        self.live_count += reads.live_count;
        self.live_baseline_cost_usd += reads.live_baseline_cost_usd;
    }
}

/// The windows of a request, and how it is drawn.
struct Plan {
    now_ms: f64,
    window: UsageWindow,
    previous: Option<UsageWindow>,
    range_end_ms: f64,
    turn_group_ms: f64,
    kinds: BucketKinds,
}

/// The number of a list's items. No list here comes near 2^53 of them.
#[expect(clippy::cast_precision_loss, reason = "said above")]
const fn count(length: usize) -> Number {
    Number::new(length as f64)
}

pub struct UsageStatsService<Host> {
    host: Host,
    zone: TimeZone,
}

impl<Host: UsageStatsHost> UsageStatsService<Host> {
    /// `zone` is the user's own, which the days are counted in.
    pub const fn new(host: Host, zone: TimeZone) -> Self {
        Self { host, zone }
    }

    /// Everything the usage page shows.
    ///
    /// A project whose database cannot be read is left out and named. When the process that reads does not
    /// answer, the rest of the projects are left out too, and the answer says so.
    ///
    /// # Errors
    /// When the list of projects cannot be read, or the request holds a time that is none.
    pub async fn dashboard_stats(
        &self,
        request: &UsageStatsRequest,
    ) -> Result<UsageDashboardStats, UsageStatsError> {
        let plan = self.plan(request)?;
        let all_projects = matches!(request.scope, UsageStatsScope::All);
        let projects = match &request.scope {
            UsageStatsScope::Project { project_id } => vec![UsageProject {
                id: project_id.clone(),
                name: String::new(),
            }],
            UsageStatsScope::All => self.host.projects().map_err(UsageStatsError::Projects)?,
        };
        let mut sums = AllProjects::default();
        for project in projects {
            if !self.host.project_db_exists(&project.id) {
                continue;
            }
            match self
                .read_project(&project.id, &plan, &request.live_sessions)
                .await
            {
                Ok(reads) => {
                    if all_projects {
                        sums.summaries.push(self.summarize(project, &reads));
                    }
                    sums.add(reads);
                }
                Err(UsageReadError::WorkerUnavailable(message)) => {
                    tracing::warn!(
                        "[usage-stats] Usage read stopped, the retrieval worker is unavailable: {message}"
                    );
                    sums.index_restarting = true;
                    break;
                }
                Err(error) => {
                    tracing::warn!(
                        "[usage-stats] Skipping unreadable project DB {}: {error}",
                        project.id
                    );
                    sums.skipped.push(UsageDashboardStatsSkippedProject {
                        project_id: project.id,
                        project_name: project.name,
                    });
                }
            }
        }
        Ok(self.assemble(request, &plan, sums))
    }

    fn plan(&self, request: &UsageStatsRequest) -> Result<Plan, InvalidTime> {
        let now_ms = self.host.now_ms();
        let bucketing = resolve_bucketing(request.period, now_ms, &self.zone)?;
        let mut kinds = bucketing.kinds;
        let bounded = request.drill.is_some() || request.custom_window.is_some();
        // The original keeps the period's own group here, though the charts of a day have other buckets.
        let turn_group_ms = if kinds.token_bucket_kind == ChartBucketKind::FiveMinutes && !bounded {
            TURN_GROUP_MS
        } else {
            COST_GROUP_MS
        };
        let (window, previous) = if let Some(drill) = request.drill {
            let day = LocalTime::new(drill.day_start_ms.get(), &self.zone).ok_or(InvalidTime)?;
            let window = bounded_window(day.day_plus(0), day.day_plus(1))?;
            let previous =
                resolve_previous_window(request.period, day.day_plus(0), true, &self.zone)?;
            kinds = BucketKinds {
                token_bucket_kind: ChartBucketKind::HalfHour,
                cost_bucket_kind: ChartBucketKind::Hour,
            };
            (window, previous)
        } else if let Some(custom) = request.custom_window {
            let (since_ms, until_ms) = (custom.since_ms.get(), custom.until_ms.get());
            let window = bounded_window(since_ms, until_ms)?;
            let previous = bounded_window(since_ms - (until_ms - since_ms), since_ms)?;
            (window, Some(previous))
        } else {
            let previous = match bucketing.since_ms {
                Some(since_ms) => {
                    resolve_previous_window(request.period, since_ms.get(), false, &self.zone)?
                }
                None => None,
            };
            let window = UsageWindow {
                since_iso: bucketing.since_iso,
                since_ms: bucketing.since_ms,
                ..UsageWindow::default()
            };
            (window, previous)
        };
        let range_end_ms = window
            .until_ms
            .map_or(now_ms, |until_ms| until_ms.get().min(now_ms));
        if request.drill.is_none() && request.custom_window.is_some() {
            let since_ms = window.since_ms.map_or(now_ms, Number::get);
            kinds = resolve_all_time_bucket_kinds(since_ms, range_end_ms);
        }
        Ok(Plan {
            now_ms,
            window,
            previous,
            range_end_ms,
            turn_group_ms,
            kinds,
        })
    }

    async fn read_project(
        &self,
        project_id: &str,
        plan: &Plan,
        live_sessions: &[LiveSessionRow],
    ) -> Result<ProjectReads, UsageReadError> {
        let reader = self.host.open_reader(project_id)?;
        let window = &plan.window;
        let totals = reader.usage_totals(window).await?;
        let rollup = reader.usage_rollup(window).await?;
        let cost_groups = reader.usage_cost_groups(window, COST_GROUP_MS).await?;
        let turn_groups = reader.turn_groups(window, plan.turn_group_ms).await?;
        let subagent_totals = reader.subagent_totals(window).await?;
        let background_groups = reader.background_call_groups(window, COST_GROUP_MS).await?;
        let design_agent_groups = reader.design_agent_groups(window).await?;
        let activity = reader.activity_totals(window).await?;
        let earliest_turn_ms = reader.earliest_turn_ms().await?;
        let previous = match &plan.previous {
            Some(previous) => Some(WindowReads {
                totals: reader.usage_totals(previous).await?,
                turn_groups: reader.turn_groups(previous, plan.turn_group_ms).await?,
                subagent_totals: reader.subagent_totals(previous).await?,
                activity: reader.activity_totals(previous).await?,
            }),
            None => None,
        };
        let live_ids: Vec<String> = live_sessions
            .iter()
            .filter(|live| live.project_id == project_id)
            .map(|live| live.session_record_id.clone())
            .collect();
        let (live_count, live_baseline_cost_usd) = if live_ids.is_empty() {
            (Number::ZERO, Number::ZERO)
        } else {
            let represented = reader.count_sessions_represented(window, &live_ids).await?;
            let sums = reader.sum_sessions_represented(window, &live_ids).await?;
            (count(live_ids.len()) - represented, sums.cost_usd)
        };
        Ok(ProjectReads {
            current: WindowReads {
                totals,
                turn_groups,
                subagent_totals,
                activity,
            },
            rollup,
            cost_groups,
            background_groups,
            design_agent_groups,
            earliest_turn_ms,
            previous,
            live_count,
            live_baseline_cost_usd,
        })
    }

    /// The project's row in the table of all projects.
    fn summarize(&self, project: UsageProject, reads: &ProjectReads) -> ProjectUsageSummary {
        let WindowReads {
            totals,
            turn_groups,
            activity,
            ..
        } = &reads.current;
        let mut tokens_by_agent: IndexMap<&str, Number> = IndexMap::new();
        for row in &reads.rollup {
            if let Some(agent) = row.agent.as_deref() {
                *tokens_by_agent.entry(agent).or_default() += row.input_tokens + row.output_tokens;
            }
        }
        // The first of the agents with the most tokens.
        let mut top: Option<(&str, Number)> = None;
        for (agent, tokens) in tokens_by_agent {
            if tokens > top.map_or(Number::new(-1.0), |(_, most)| most) {
                top = Some((agent, tokens));
            }
        }
        let last_active_ms = totals
            .max_session_started_at
            .as_deref()
            .map(|started_at| parse_date(started_at, &self.zone))
            .filter(|moment| !moment.is_nan());
        ProjectUsageSummary {
            project_id: project.id,
            project_name: project.name,
            input_tokens: turn_groups.iter().map(|group| group.input_tokens).sum(),
            output_tokens: turn_groups.iter().map(|group| group.output_tokens).sum(),
            cache_read_tokens: Some(
                turn_groups
                    .iter()
                    .map(|group| group.cache_read_tokens)
                    .sum(),
            ),
            cost_usd: totals.total_cost_usd,
            session_count: totals.session_count + reads.live_count,
            tool_call_count: totals.tool_call_count,
            lines_added: totals.lines_added,
            lines_removed: totals.lines_removed,
            files_changed: totals.files_changed,
            total_duration_ms: totals.total_duration_ms,
            active_ms: activity.active_ms,
            waiting_ms: activity.waiting_ms,
            active_sessions_covered: activity.sessions_covered,
            last_active_ms: last_active_ms.map(Number::new),
            top_agent: top.map(|(agent, _)| agent.to_owned()),
        }
    }

    /// All time starts at the first turn or session there is.
    fn earliest_ms(
        &self,
        turn_groups: &[GroupedTurnUsageRow],
        totals: &UsageWindowTotals,
    ) -> Option<f64> {
        let first_session = totals
            .min_session_started_at
            .as_deref()
            .map(|started_at| parse_date(started_at, &self.zone));
        turn_groups
            .iter()
            .map(|group| group.bucket_start_ms.get())
            .chain(first_session)
            .filter(|moment| !moment.is_nan())
            .min_by(f64::total_cmp)
    }

    fn assemble(
        &self,
        request: &UsageStatsRequest,
        plan: &Plan,
        sums: AllProjects,
    ) -> UsageDashboardStats {
        let zone = &self.zone;
        let AllProjects {
            current, previous, ..
        } = &sums;
        let totals = merge_usage_totals(&current.totals);
        let mut kinds = plan.kinds;
        let range_start_ms = if let Some(since_ms) = plan.window.since_ms {
            since_ms.get()
        } else {
            let start = self
                .earliest_ms(&current.turn_groups, &totals)
                .unwrap_or(plan.now_ms);
            kinds = resolve_all_time_bucket_kinds(start, plan.range_end_ms);
            start
        };
        let starts = |kind| build_bucket_starts(range_start_ms, plan.range_end_ms, kind, zone);
        let token_starts = starts(kinds.token_bucket_kind);
        let is_live = request.period == UsageTimePeriod::Live
            && request.drill.is_none()
            && request.custom_window.is_none();
        let cost_starts = if is_live {
            Vec::new()
        } else {
            starts(kinds.cost_bucket_kind)
        };
        let shown_start_ms = token_starts
            .first()
            .copied()
            .unwrap_or_else(|| bucket_start_for(range_start_ms, kinds.token_bucket_kind, zone));
        let by_subagent_type = merge_subagent_totals(&current.subagent_totals);
        let mut kpis = compute_kpis(
            &totals,
            &current.turn_groups,
            plan.range_end_ms - shown_start_ms,
            &by_subagent_type,
            current.activity,
        );
        kpis.session_count += sums.live_count;
        let previous_kpis = plan.previous.as_ref().map(|window| {
            let length = |end: Option<Number>| end.map_or(0.0, Number::get);
            compute_kpis(
                &merge_usage_totals(&previous.totals),
                &previous.turn_groups,
                length(window.until_ms) - length(window.since_ms),
                &merge_subagent_totals(&previous.subagent_totals),
                previous.activity,
            )
        });
        let by_agent = build_agent_breakdown(&sums.rollup);
        let mut subagent_blind_agents: Vec<String> = by_agent
            .iter()
            .filter_map(|row| row.agent.clone())
            .filter(|agent| !self.host.reports_subagent_usage(agent))
            .collect();
        subagent_blind_agents.sort_by(|first, second| js::compare_units(first, second));
        let turn_groups = &current.turn_groups;
        let all_projects = matches!(request.scope, UsageStatsScope::All);
        UsageDashboardStats {
            scope: request.scope.clone(),
            period: request.period.into(),
            range_start_ms: shown_start_ms.into(),
            range_end_ms: plan.range_end_ms.into(),
            bucket_size_ms: kinds.token_bucket_kind.nominal_ms().into(),
            cost_bucket_size_ms: kinds.cost_bucket_kind.nominal_ms().into(),
            generated_at_ms: plan.now_ms.into(),
            kpis,
            previous_kpis,
            token_series: fold_token_series(
                turn_groups,
                &token_starts,
                kinds.token_bucket_kind,
                zone,
            ),
            cost_series: fold_cost_series(
                &sums.cost_groups,
                &cost_starts,
                kinds.cost_bucket_kind,
                zone,
            ),
            token_model_series: Some(fold_token_model_series(
                turn_groups,
                &token_starts,
                kinds.token_bucket_kind,
                zone,
            )),
            by_model: build_model_breakdown(&sums.rollup),
            by_agent,
            by_effort: build_effort_breakdown(&sums.rollup),
            by_subagent_type,
            subagent_blind_agents,
            live_ledger_baseline: UsageDashboardStatsLiveLedgerBaseline {
                cost_usd: sums.live_baseline_cost_usd,
            },
            earliest_turn_ms: sums.earliest_turn_ms,
            background: Some(fold_background_usage(&sums.background_groups, zone)),
            design_agents: Some(fold_design_agent_usage(&sums.design_agent_groups)),
            per_project: all_projects.then_some(sums.summaries),
            skipped_projects: (all_projects && !sums.skipped.is_empty()).then_some(sums.skipped),
            index_restarting: sums.index_restarting.then_some(true),
        }
    }
}
