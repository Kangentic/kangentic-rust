//! `task-report-assemble.ts`: puts the report of a finished task together from the rows that were read for it.
//!
//! A moment is an `f64` of milliseconds since 1970, and `NaN` for a text that is no date, as in the original.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use indexmap::{IndexMap, IndexSet};
use jiff::tz::TimeZone;
use kangentic_activity_tracking::SessionActivityInterval;
use kangentic_activity_tracking::local_time::{InvalidTime, iso_text, parse_date};
use kangentic_db_repositories::{
    DesignAgentUsageRow, TaskBackgroundCallRow, TaskReportSessionRecord, parse_tool_breakdown,
};
use kangentic_i18n::compare_text;
use kangentic_retrieval_index::task_knowledge::TaskKnowledge;
use kangentic_shared_domain::activity_engine::ActivityDisposition;
use kangentic_shared_domain::agent::{base_model_label, parse_model_id};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    ActivityState, AutomationRun, AutomationRunStatus, BackgroundCallJob, Number, OrUnknown,
    SessionSummary, Swimlane, SwimlaneRole, TaskMoveRecord, TaskReport, TaskReportActivity,
    TaskReportActivityBand, TaskReportActivityKind, TaskReportActivitySplit, TaskReportAgentKind,
    TaskReportAgentTokenSource, TaskReportAgentUsage, TaskReportAgentsTotal,
    TaskReportBackgroundCall, TaskReportBackgroundCallsTotal, TaskReportCallOutcome,
    TaskReportColumn, TaskReportConversation, TaskReportKnowledge, TaskReportKnowledgeCommit,
    TaskReportRouteColumn, TaskReportRun, TaskReportRunsTotal, TaskReportSummaryState,
    TaskReportTotals, TaskReportVisit,
};
use kangentic_usage_stats::{LegReading, leg_deltas};
use serde::Deserialize;

/// A stay has to share this much with a run to count as one of its columns.
const RUN_COLUMN_MIN_OVERLAP_MS: f64 = 10_000.0;

/// `TaskConversationUsageRow`: what the search index counted of one conversation.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskConversationUsage {
    pub agent_session_id: Option<String>,
    pub fresh_input_tokens: Number,
    pub cache_write_tokens: Number,
    pub cache_read_tokens: Number,
    pub output_tokens: Number,
}

/// `TaskReportInput`: what was read of the task.
#[derive(Debug, Clone)]
pub struct TaskReportInput {
    pub sessions: Vec<TaskReportSessionRecord>,
    pub swimlanes: Vec<Swimlane>,
    pub moves: Vec<TaskMoveRecord>,
    pub intervals: Vec<SessionActivityInterval>,
    pub summary: Option<SessionSummary>,
    pub automation_runs: Vec<AutomationRun>,
    /// The Condition of each automation that has one, by the automation's id.
    pub conditions: HashMap<String, String>,
    pub background_calls: Vec<TaskBackgroundCallRow>,
    /// `None` when the index could not be asked.
    pub ledger: Option<Vec<TaskConversationUsage>>,
    pub design_agent_usage: Vec<DesignAgentUsageRow>,
    pub knowledge: Option<TaskKnowledge>,
    pub summary_state: TaskReportSummaryState,
    pub now_ms: f64,
}

type Columns = HashMap<String, TaskReportColumn>;

/// The task was in this column from one move to the next.
struct Stay<'a> {
    column: &'a TaskReportColumn,
    start_ms: f64,
    end_ms: f64,
}

/// A part of an activity interval that lies in one column.
#[derive(Clone, Copy)]
struct Band<'a> {
    session_id: &'a str,
    start_ms: f64,
    end_ms: f64,
    kind: TaskReportActivityKind,
    column: Option<&'a TaskReportColumn>,
}

#[derive(Clone, Copy, Default)]
struct Split {
    active_ms: f64,
    waiting_ms: f64,
}

impl Split {
    fn add(&mut self, kind: TaskReportActivityKind, milliseconds: f64) {
        if kind == TaskReportActivityKind::Active {
            self.active_ms += milliseconds;
        } else {
            self.waiting_ms += milliseconds;
        }
    }
}

/// `Date.parse(text)`
fn moment(text: &str) -> f64 {
    parse_date(text, &TimeZone::system())
}

/// `Math.max(left, right)`, which is `NaN` when either is.
fn larger(left: f64, right: f64) -> f64 {
    if left.is_nan() || right.is_nan() {
        f64::NAN
    } else {
        left.max(right)
    }
}

/// `Math.min(left, right)`
fn smaller(left: f64, right: f64) -> f64 {
    -larger(-left, -right)
}

/// `(left, right) => left - right`
fn by_size(left: f64, right: f64) -> Ordering {
    left.partial_cmp(&right).unwrap_or(Ordering::Equal)
}

/// What JavaScript takes for true of a text that may be missing.
fn filled(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

fn columns_of(swimlanes: &[Swimlane]) -> Columns {
    let columns = swimlanes.iter().map(|lane| {
        let column = TaskReportColumn {
            swimlane_id: lane.id.clone(),
            name: lane.name.clone(),
            color: lane.color.clone(),
            icon: lane.icon.clone(),
            role: lane.role.clone(),
        };
        (lane.id.clone(), column)
    });
    columns.collect()
}

fn has_role(column: &TaskReportColumn, role: SwimlaneRole) -> bool {
    column.role.as_ref().is_some_and(|own| *own == role)
}

fn is_working_column(column: &TaskReportColumn) -> bool {
    !has_role(column, SwimlaneRole::Todo) && !has_role(column, SwimlaneRole::Done)
}

fn end_of(record: &TaskReportSessionRecord) -> Option<&str> {
    record
        .suspended_at
        .as_deref()
        .or(record.exited_at.as_deref())
}

/// The agent's own id of the conversation, or that of the only run it has.
fn conversation_of(record: &TaskReportSessionRecord) -> &str {
    record.agent_session_id.as_deref().unwrap_or(&record.id)
}

fn isolated_column_of(record: &TaskReportSessionRecord) -> Option<&str> {
    filled(record.isolated_swimlane_id.as_deref())
}

fn stays<'a>(moves: &[TaskMoveRecord], columns: &'a Columns, now_ms: f64) -> Vec<Stay<'a>> {
    let stays = moves.iter().enumerate().filter_map(|(index, moved)| {
        let column = columns.get(&moved.to_swimlane_id)?;
        let start_ms = moment(&moved.at);
        let end_ms = moves.get(index + 1).map_or(now_ms, |next| moment(&next.at));
        (!start_ms.is_nan() && !end_ms.is_nan()).then(|| Stay {
            column,
            start_ms,
            end_ms: start_ms.max(end_ms),
        })
    });
    stays.collect()
}

fn kind_of(interval: &SessionActivityInterval) -> TaskReportActivityKind {
    if interval.disposition == ActivityDisposition::Active {
        TaskReportActivityKind::Active
    } else if interval.state == ActivityState::Permission {
        TaskReportActivityKind::Approval
    } else {
        TaskReportActivityKind::Waiting
    }
}

/// The intervals that are over, cut to the span of the task and at every move, the oldest first.
fn bands_of<'a>(
    intervals: &'a [SessionActivityInterval],
    stays: &[Stay<'a>],
    span_start_ms: Option<f64>,
    span_end_ms: Option<f64>,
) -> Vec<Band<'a>> {
    let mut bands = Vec::new();
    for interval in intervals {
        let (Some(_), Some(ended_ms)) = (interval.duration_ms, interval.ended_ms) else {
            continue;
        };
        let (started_ms, ended_ms) = (interval.started_ms.get(), ended_ms.get());
        let start_ms = span_start_ms.map_or(started_ms, |span| larger(started_ms, span));
        let end_ms = span_end_ms.map_or(ended_ms, |span| smaller(ended_ms, span));
        if end_ms <= start_ms {
            continue;
        }
        let is_inside = |moment: &f64| *moment > start_ms && *moment < end_ms;
        let ends = stays.iter().flat_map(|stay| [stay.start_ms, stay.end_ms]);
        let mut boundaries: Vec<f64> = std::iter::once(start_ms)
            .chain(ends.filter(is_inside))
            .collect();
        boundaries.sort_by(|left, right| by_size(*left, *right));
        boundaries.dedup();
        boundaries.push(end_ms);
        for piece in boundaries.windows(2) {
            let (start_ms, end_ms) = (piece[0], piece[1]);
            let middle = f64::midpoint(start_ms, end_ms);
            let stay = stays
                .iter()
                .find(|stay| stay.start_ms <= middle && middle < stay.end_ms);
            bands.push(Band {
                session_id: &interval.session_id,
                start_ms,
                end_ms,
                kind: kind_of(interval),
                column: stay.map(|stay| stay.column),
            });
        }
    }
    bands.sort_by(|left, right| by_size(left.start_ms, right.start_ms));
    bands
}

/// Takes out what two sessions did at the same time, so that no moment counts twice.
fn on_one_line<'a>(bands: &[Band<'a>]) -> Vec<Band<'a>> {
    let mut line = Vec::new();
    let mut reached_ms = f64::NEG_INFINITY;
    for band in bands {
        let start_ms = larger(band.start_ms, reached_ms);
        if band.end_ms <= start_ms {
            continue;
        }
        line.push(Band { start_ms, ..*band });
        reached_ms = band.end_ms;
    }
    line
}

fn activity_of(bands: &[Band<'_>]) -> Result<Option<TaskReportActivity>, InvalidTime> {
    if bands.is_empty() {
        return Ok(None);
    }
    let (mut split, mut approval_ms, mut drawn) = (Split::default(), 0.0, Vec::new());
    for band in bands {
        let duration_ms = band.end_ms - band.start_ms;
        split.add(band.kind, duration_ms);
        if band.kind == TaskReportActivityKind::Approval {
            approval_ms += duration_ms;
        }
        drawn.push(TaskReportActivityBand {
            started_at: iso_text(band.start_ms)?,
            duration_ms: duration_ms.into(),
            kind: band.kind,
            swimlane_id: band.column.map(|column| column.swimlane_id.clone()),
        });
    }
    Ok(Some(TaskReportActivity {
        active_ms: split.active_ms.into(),
        waiting_ms: split.waiting_ms.into(),
        approval_ms: approval_ms.into(),
        bands: drawn,
    }))
}

/// How the agents spent this time. Nobody knows when no activity was written down.
fn split_of(bands: Option<&[Band<'_>]>, start_ms: f64, end_ms: f64) -> TaskReportActivitySplit {
    let split = bands.map(|bands| {
        let mut split = Split::default();
        for band in bands.iter().take_while(|band| band.start_ms < end_ms) {
            let overlap_ms = smaller(end_ms, band.end_ms) - larger(start_ms, band.start_ms);
            // As in the original, a time that is no number is not left out.
            if overlap_ms <= 0.0 {
                continue;
            }
            split.add(band.kind, overlap_ms);
        }
        split
    });
    TaskReportActivitySplit {
        active_ms: split.map(|split| split.active_ms.into()),
        waiting_ms: split.map(|split| split.waiting_ms.into()),
    }
}

/// `addReported`: a sum that stays empty until something is known.
fn add_reported(total: &mut Option<Number>, value: Option<Number>) {
    if let Some(value) = value {
        *total = Some(total.unwrap_or(Number::ZERO) + value);
    }
}

fn route_of(
    stays: &[Stay<'_>],
    swimlanes: &[Swimlane],
    bands: Option<&[Band<'_>]>,
) -> Result<Vec<TaskReportRouteColumn>, InvalidTime> {
    let mut by_column: IndexMap<&str, TaskReportRouteColumn> = IndexMap::new();
    let nothing_yet = bands.map(|_| Number::ZERO);
    for stay in stays.iter().filter(|stay| is_working_column(stay.column)) {
        let column = stay.column;
        let entry = by_column
            .entry(&column.swimlane_id)
            .or_insert_with(|| TaskReportRouteColumn {
                swimlane_id: column.swimlane_id.clone(),
                name: column.name.clone(),
                color: column.color.clone(),
                icon: column.icon.clone(),
                role: column.role.clone(),
                active_ms: nothing_yet,
                waiting_ms: nothing_yet,
                total_ms: Number::ZERO,
                visits: Vec::new(),
            });
        let duration_ms = Number::new(stay.end_ms - stay.start_ms);
        let split = split_of(bands, stay.start_ms, stay.end_ms);
        entry.total_ms += duration_ms;
        entry.visits.push(TaskReportVisit {
            active_ms: split.active_ms,
            waiting_ms: split.waiting_ms,
            started_at: iso_text(stay.start_ms)?,
            duration_ms,
        });
        add_reported(&mut entry.active_ms, split.active_ms);
        add_reported(&mut entry.waiting_ms, split.waiting_ms);
    }
    let positions: HashMap<&str, f64> = swimlanes
        .iter()
        .map(|lane| (lane.id.as_str(), lane.position.get()))
        .collect();
    let position = |column: &TaskReportRouteColumn| {
        positions
            .get(column.swimlane_id.as_str())
            .copied()
            .unwrap_or_default()
    };
    let mut route: Vec<_> = by_column.into_values().collect();
    route.sort_by(|left, right| by_size(position(left), position(right)));
    Ok(route)
}

/// `assembleTaskRoute`: the columns the task went through, and how long it was in each.
///
/// # Errors
/// When a time is one no `Date` can hold.
pub fn assemble_task_route(
    swimlanes: &[Swimlane],
    moves: &[TaskMoveRecord],
    now_ms: f64,
) -> Result<Vec<TaskReportRouteColumn>, InvalidTime> {
    let columns = columns_of(swimlanes);
    route_of(&stays(moves, &columns, now_ms), swimlanes, None)
}

fn model_label(display_name: Option<&str>, model_id: Option<&str>) -> Option<String> {
    filled(model_id).or(filled(display_name))?;
    let base_id = parse_model_id(model_id.unwrap_or_default()).base_id;
    Some(base_model_label(display_name, &base_id))
}

/// The label of a model that is known by its id alone.
fn label_of_id(model_id: Option<&str>) -> Option<String> {
    model_label(None, model_id)
}

/// The columns the task was in while this ran, or the one column that ran it apart from the rest.
fn columns_of_run(
    record: &TaskReportSessionRecord,
    stays: &[Stay<'_>],
    columns: &Columns,
    now_ms: f64,
) -> Vec<TaskReportColumn> {
    if let Some(isolated) = isolated_column_of(record) {
        return columns.get(isolated).cloned().into_iter().collect();
    }
    let start_ms = moment(&record.started_at);
    let end_ms = filled(end_of(record)).map_or(now_ms, moment);
    let overlaps: Vec<(&TaskReportColumn, f64)> = stays
        .iter()
        .filter(|stay| is_working_column(stay.column))
        .map(|stay| {
            let overlap_ms = smaller(end_ms, stay.end_ms) - larger(start_ms, stay.start_ms);
            (stay.column, overlap_ms)
        })
        .filter(|(_, overlap_ms)| *overlap_ms > 0.0)
        .collect();
    let mut worked: Vec<_> = overlaps
        .iter()
        .filter(|(_, overlap_ms)| *overlap_ms >= RUN_COLUMN_MIN_OVERLAP_MS)
        .collect();
    if worked.is_empty() {
        let longest = overlaps
            .iter()
            .reduce(|longest, entry| if entry.1 > longest.1 { entry } else { longest });
        worked.extend(longest);
    }
    worked.dedup_by(|next, last| next.0.swimlane_id == last.0.swimlane_id);
    worked
        .into_iter()
        .map(|(column, _)| (*column).clone())
        .collect()
}

fn conversations_of(
    input: &TaskReportInput,
    stays: &[Stay<'_>],
    columns: &Columns,
    bands: &[Band<'_>],
) -> Vec<TaskReportConversation> {
    let mut run_splits: HashMap<&str, Split> = HashMap::new();
    for band in bands {
        let split = run_splits.entry(band.session_id).or_default();
        split.add(band.kind, band.end_ms - band.start_ms);
    }
    let readings = input.sessions.iter().map(|record| LegReading {
        record_id: record.id.clone(),
        lineage_id: record.agent_session_id.clone(),
        started_at: record.started_at.clone(),
        cumulative_cost_usd: record.total_cost_usd,
        cumulative_duration_ms: record.total_duration_ms,
    });
    let shares = leg_deltas(&readings.collect::<Vec<_>>());
    let has_cost = |record: &&TaskReportSessionRecord| record.total_cost_usd.is_some();
    let mut records: Vec<_> = input.sessions.iter().filter(has_cost).collect();
    records.sort_by(|left, right| compare_text(&left.started_at, &right.started_at));

    let mut conversations: IndexMap<&str, TaskReportConversation> = IndexMap::new();
    for record in records {
        let id = conversation_of(record);
        let conversation = conversations
            .entry(id)
            .or_insert_with(|| TaskReportConversation {
                conversation_id: id.to_owned(),
                isolated_column: isolated_column_of(record).and_then(|id| columns.get(id).cloned()),
                runs: Vec::new(),
            });
        let share = shares.get(&record.id);
        let split = run_splits.get(record.id.as_str());
        conversation.runs.push(TaskReportRun {
            active_ms: split.map(|split| split.active_ms.into()),
            waiting_ms: split.map(|split| split.waiting_ms.into()),
            record_id: record.id.clone(),
            agent: record.session_type.clone(),
            started_at: record.started_at.clone(),
            exit_code: record.exit_code,
            model: model_label(
                record.model_display_name.as_deref(),
                record.model_id.as_deref(),
            ),
            effort: record.applied_effort.clone(),
            permission_mode: record.permission_mode.clone(),
            cost_usd: share.and_then(|share| share.cost_usd),
            runtime_ms: share.and_then(|share| share.duration_ms),
            tool_call_count: record.tool_call_count.unwrap_or(Number::ZERO),
            compaction_count: record.compaction_count,
            tool_breakdown: parse_tool_breakdown(record.tool_breakdown.as_deref()),
            columns: columns_of_run(record, stays, columns, input.now_ms),
        });
    }
    conversations.into_values().collect()
}

/// What came of an automation. The outer `None` is for a run no background call was asked about.
fn outcome_of(run: &AutomationRun) -> Option<Option<TaskReportCallOutcome>> {
    let has_check = matches!(run.check, Some(Some(_)));
    if run.condition_met.is_none() {
        return has_check.then_some(Some(TaskReportCallOutcome::Error));
    }
    // A status the app does not know has no outcome.
    Some(run.status.known().map(|status| match status {
        AutomationRunStatus::Succeeded | AutomationRunStatus::Running => TaskReportCallOutcome::Ran,
        AutomationRunStatus::Skipped => TaskReportCallOutcome::Skipped,
        AutomationRunStatus::Failed | AutomationRunStatus::Interrupted => {
            TaskReportCallOutcome::Error
        }
    }))
}

fn reason_of(run: &AutomationRun, outcome: Option<TaskReportCallOutcome>) -> Option<String> {
    let (answered, detail) = (run.condition_reason.as_ref(), run.detail.as_ref());
    let detail_counts_more = match outcome {
        Some(TaskReportCallOutcome::Error) => true,
        Some(TaskReportCallOutcome::Skipped) => run.condition_met == Some(true),
        _ => false,
    };
    let reason = if detail_counts_more {
        detail.or(answered)
    } else {
        answered.or(detail)
    };
    reason.cloned()
}

fn background_calls_of(
    input: &TaskReportInput,
    columns: &Columns,
) -> Vec<TaskReportBackgroundCall> {
    let calls: HashMap<&str, &TaskBackgroundCallRow> = input
        .background_calls
        .iter()
        .map(|call| (call.id.as_str(), call))
        .collect();
    let mut of_automations: HashSet<&str> = HashSet::new();
    let mut rows = Vec::new();
    for run in &input.automation_runs {
        let check = run.check.as_ref().and_then(Option::as_ref);
        of_automations.extend(check.and_then(|check| filled(Some(&check.call_id))));
        let Some(outcome) = outcome_of(run) else {
            continue;
        };
        let call = check.and_then(|check| calls.get(check.call_id.as_str()));
        let job = call.and_then(|call| call.job.known());
        let mut tokens = None;
        if let Some(check) = check {
            for part in [
                check.input_tokens,
                check.output_tokens,
                check.cache_creation_input_tokens,
                check.cache_read_input_tokens,
            ] {
                add_reported(&mut tokens, part);
            }
        }
        rows.push(TaskReportBackgroundCall {
            call_id: check.map(|check| check.call_id.clone()),
            job: OrUnknown::Known(job.unwrap_or(BackgroundCallJob::ConditionCheck)),
            column: columns.get(&run.swimlane_id).cloned(),
            automation_name: Some(run.automation_name.clone()),
            automation_type: Some(run.r#type.clone()),
            condition: input.conditions.get(&run.automation_id).cloned(),
            outcome,
            reason: reason_of(run, outcome),
            started_at: run.started_at.clone(),
            model: label_of_id(check.and_then(|check| check.model.as_deref())),
            effort: check.and_then(|check| check.effort.clone()),
            duration_ms: check.map(|check| check.duration_ms),
            cost_usd: check.and_then(|check| check.cost_usd),
            tokens,
        });
    }
    for call in &input.background_calls {
        let is_listed_with_a_run = of_automations.contains(call.id.as_str());
        let own_job = call.job.known().filter(|job| {
            !matches!(
                job,
                BackgroundCallJob::ConditionCheck | BackgroundCallJob::WorkflowStep
            )
        });
        let Some(job) = own_job.filter(|_| !is_listed_with_a_run) else {
            continue;
        };
        rows.push(TaskReportBackgroundCall {
            call_id: Some(call.id.clone()),
            job: OrUnknown::Known(job),
            column: call
                .swimlane_id
                .as_deref()
                .and_then(|id| columns.get(id).cloned()),
            automation_name: None,
            automation_type: None,
            condition: None,
            outcome: None,
            reason: None,
            started_at: call.started_at.clone(),
            model: label_of_id(call.model_id.as_deref()),
            effort: call.effort.clone(),
            duration_ms: Some(call.duration_ms),
            cost_usd: call.cost_usd,
            tokens: call.tokens,
        });
    }
    rows.sort_by(|left, right| compare_text(&left.started_at, &right.started_at));
    rows
}

/// The whole time comes from the activity, not from the runs, which can be at the same time.
fn runs_total_of(
    conversations: &[TaskReportConversation],
    activity: Option<&TaskReportActivity>,
) -> TaskReportRunsTotal {
    let mut total = TaskReportRunsTotal {
        run_count: Number::ZERO,
        runtime_ms: None,
        active_ms: activity.map(|activity| activity.active_ms),
        waiting_ms: activity.map(|activity| activity.waiting_ms),
        cost_usd: None,
        tool_call_count: Number::ZERO,
        compaction_count: Number::ZERO,
    };
    for run in conversations
        .iter()
        .flat_map(|conversation| &conversation.runs)
    {
        total.run_count += Number::new(1.0);
        add_reported(&mut total.runtime_ms, run.runtime_ms);
        add_reported(&mut total.cost_usd, run.cost_usd);
        total.tool_call_count += run.tool_call_count;
        total.compaction_count += run.compaction_count;
    }
    total
}

/// The different values, in the order they came.
fn join_distinct<'a>(values: impl Iterator<Item = Option<&'a str>>) -> Option<String> {
    let distinct: IndexSet<&str> = values.filter_map(filled).collect();
    let joined = distinct.into_iter().collect::<Vec<_>>().join(", ");
    (!joined.is_empty()).then_some(joined)
}

#[derive(Clone, Copy)]
struct AgentTokens {
    input: Number,
    output: Number,
    cache_read: Option<Number>,
}

/// The tokens of the task's own conversation, and of those that columns ran apart from it.
#[derive(Default)]
struct TaskTokens {
    main: Option<AgentTokens>,
    isolated: Option<AgentTokens>,
}

impl TaskTokens {
    fn add(&mut self, is_isolated: bool, tokens: AgentTokens) {
        let entry = if is_isolated {
            &mut self.isolated
        } else {
            &mut self.main
        };
        match entry {
            None => *entry = Some(tokens),
            Some(entry) => {
                entry.input += tokens.input;
                entry.output += tokens.output;
                add_reported(&mut entry.cache_read, tokens.cache_read);
            }
        }
    }

    /// `ledgerTokensByKind`
    fn of_ledger(ledger: &[TaskConversationUsage], isolated: &HashSet<&str>) -> Self {
        let mut tokens = Self::default();
        for row in ledger {
            let is_isolated = row
                .agent_session_id
                .as_deref()
                .is_some_and(|id| isolated.contains(id));
            tokens.add(
                is_isolated,
                AgentTokens {
                    input: row.fresh_input_tokens + row.cache_write_tokens,
                    output: row.output_tokens,
                    cache_read: Some(row.cache_read_tokens),
                },
            );
        }
        tokens
    }

    /// `sessionTokensByKind`: a run goes on with the numbers of the one before it, so the last one counts.
    fn of_sessions(sessions: &[TaskReportSessionRecord], isolated: &HashSet<&str>) -> Self {
        let mut latest: IndexMap<&str, &TaskReportSessionRecord> = IndexMap::new();
        for record in sessions {
            let has_tokens =
                record.total_input_tokens.is_some() || record.total_output_tokens.is_some();
            if record.total_cost_usd.is_none() || !has_tokens {
                continue;
            }
            let newest = latest.entry(conversation_of(record)).or_insert(record);
            let order = js::compare_units(&record.started_at, &newest.started_at)
                .then(js::compare_units(&record.id, &newest.id));
            if order.is_gt() {
                *newest = record;
            }
        }
        let mut tokens = Self::default();
        for (conversation, record) in latest {
            tokens.add(
                isolated.contains(conversation),
                AgentTokens {
                    input: record.total_input_tokens.unwrap_or(Number::ZERO),
                    output: record.total_output_tokens.unwrap_or(Number::ZERO),
                    cache_read: None,
                },
            );
        }
        tokens
    }
}

fn task_agent_row(
    kind: TaskReportAgentKind,
    conversations: &[&TaskReportConversation],
    tokens: Option<AgentTokens>,
) -> Option<TaskReportAgentUsage> {
    if conversations.is_empty() && tokens.is_none() {
        return None;
    }
    let runs = || {
        conversations
            .iter()
            .flat_map(|conversation| &conversation.runs)
    };
    let mut cost_usd = None;
    for run in runs() {
        add_reported(&mut cost_usd, run.cost_usd);
    }
    Some(TaskReportAgentUsage {
        kind,
        model: join_distinct(runs().map(|run| run.model.as_deref())),
        effort: join_distinct(runs().map(|run| run.effort.as_deref())),
        conversation_count: conversations.len().into(),
        input_tokens: tokens.map(|tokens| tokens.input),
        output_tokens: tokens.map(|tokens| tokens.output),
        cache_read_tokens: tokens.and_then(|tokens| tokens.cache_read),
        tool_call_count: runs().map(|run| run.tool_call_count).sum(),
        cost_usd,
    })
}

fn design_agent_row(rows: &[DesignAgentUsageRow]) -> Option<TaskReportAgentUsage> {
    let mut newest = rows.first()?;
    let mut highest: IndexMap<&str, f64> = IndexMap::new();
    for row in rows {
        let conversation = row
            .usage
            .conversation_id
            .as_ref()
            .unwrap_or(&row.usage.session_id);
        let cost = highest.entry(conversation).or_default();
        *cost = cost.max(row.usage.cumulative_cost_usd.get());
        if js::compare_units(&row.recorded_at, &newest.recorded_at).is_gt() {
            newest = row;
        }
    }
    let shown = &newest.usage;
    Some(TaskReportAgentUsage {
        kind: TaskReportAgentKind::Design,
        model: model_label(
            shown.model_display_name.as_deref(),
            shown.model_id.as_deref(),
        ),
        effort: shown.effort.clone(),
        conversation_count: highest.len().into(),
        input_tokens: None,
        output_tokens: None,
        cache_read_tokens: None,
        tool_call_count: rows.iter().map(|row| row.usage.tool_call_count).sum(),
        cost_usd: Some(highest.into_values().map(Number::new).sum()),
    })
}

/// The ledger, when it has something of the task.
fn used_ledger(input: &TaskReportInput) -> Option<&[TaskConversationUsage]> {
    input.ledger.as_deref().filter(|ledger| !ledger.is_empty())
}

fn agents_of(
    input: &TaskReportInput,
    conversations: &[TaskReportConversation],
) -> Vec<TaskReportAgentUsage> {
    let isolated: HashSet<&str> = input
        .sessions
        .iter()
        .filter(|record| isolated_column_of(record).is_some())
        .map(conversation_of)
        .collect();
    let tokens = match used_ledger(input) {
        Some(ledger) => TaskTokens::of_ledger(ledger, &isolated),
        None => TaskTokens::of_sessions(&input.sessions, &isolated),
    };
    let (apart, own): (Vec<_>, Vec<_>) = conversations
        .iter()
        .partition(|conversation| isolated.contains(conversation.conversation_id.as_str()));
    let rows = [
        task_agent_row(TaskReportAgentKind::Main, &own, tokens.main),
        task_agent_row(TaskReportAgentKind::Isolated, &apart, tokens.isolated),
        design_agent_row(&input.design_agent_usage),
    ];
    rows.into_iter().flatten().collect()
}

fn agents_total_of(agents: &[TaskReportAgentUsage]) -> TaskReportAgentsTotal {
    let mut total = TaskReportAgentsTotal {
        input_tokens: None,
        output_tokens: None,
        cache_read_tokens: None,
        tool_call_count: agents.iter().map(|row| row.tool_call_count).sum(),
        cost_usd: None,
    };
    for row in agents {
        add_reported(&mut total.input_tokens, row.input_tokens);
        add_reported(&mut total.output_tokens, row.output_tokens);
        add_reported(&mut total.cache_read_tokens, row.cache_read_tokens);
        add_reported(&mut total.cost_usd, row.cost_usd);
    }
    total
}

/// One call can have answered for more than one automation, and counts once.
fn background_calls_total_of(calls: &[TaskReportBackgroundCall]) -> TaskReportBackgroundCallsTotal {
    let mut total = TaskReportBackgroundCallsTotal {
        duration_ms: None,
        cost_usd: None,
        tokens: None,
    };
    let mut counted = HashSet::new();
    for call in calls {
        if call.call_id.as_ref().is_some_and(|id| !counted.insert(id)) {
            continue;
        }
        add_reported(&mut total.duration_ms, call.duration_ms);
        add_reported(&mut total.cost_usd, call.cost_usd);
        add_reported(&mut total.tokens, call.tokens);
    }
    total
}

fn knowledge_of(knowledge: TaskKnowledge) -> TaskReportKnowledge {
    let commits = knowledge.commits.into_iter();
    TaskReportKnowledge {
        commits: commits
            .map(|commit| TaskReportKnowledgeCommit {
                sha: commit.sha,
                subject: commit.subject,
                committed_at: commit.committed_at,
            })
            .collect(),
        commit_count: knowledge.commit_count.into(),
        changed_files: knowledge.changed_files,
        changed_file_count: knowledge.changed_file_count.into(),
    }
}

/// When the work on the task began, and when it was over.
fn span_of(input: &TaskReportInput, columns: &Columns) -> (Option<String>, Option<String>) {
    let into = |moved: &TaskMoveRecord, wanted: fn(&TaskReportColumn) -> bool| {
        columns.get(&moved.to_swimlane_id).is_some_and(wanted)
    };
    let mut moves = input.moves.iter();
    let first_working = moves.find(|moved| into(moved, is_working_column));
    let mut moves = input.moves.iter().rev();
    let last_done = moves.find(|moved| into(moved, |column| has_role(column, SwimlaneRole::Done)));
    let first_start = input
        .sessions
        .iter()
        .map(|record| record.started_at.as_str())
        .min_by(|left, right| js::compare_units(left, right));
    let last_end = input
        .sessions
        .iter()
        .filter_map(end_of)
        .max_by(|left, right| js::compare_units(left, right));
    let starts = first_working
        .map(|moved| moved.at.as_str())
        .into_iter()
        .chain(first_start);
    let started_at = starts.reduce(|earliest, start| {
        if moment(start) < moment(earliest) {
            start
        } else {
            earliest
        }
    });
    let ended_at = last_done.map(|moved| moved.at.as_str()).or(last_end);
    (started_at.map(str::to_owned), ended_at.map(str::to_owned))
}

/// `assembleTaskReport`
///
/// # Errors
/// When a time is one no `Date` can hold.
pub fn assemble_task_report(input: TaskReportInput) -> Result<TaskReport, InvalidTime> {
    let columns = columns_of(&input.swimlanes);
    let stays = stays(&input.moves, &columns, input.now_ms);
    let (started_at, ended_at) = span_of(&input, &columns);
    let span_start_ms = started_at.as_deref().map(moment);
    let span_end_ms = ended_at.as_deref().map(moment);
    let bands = bands_of(&input.intervals, &stays, span_start_ms, span_end_ms);
    let line = on_one_line(&bands);
    let activity = activity_of(&line)?;
    let conversations = conversations_of(&input, &stays, &columns, &bands);
    let agents = agents_of(&input, &conversations);
    let background_calls = background_calls_of(&input, &columns);
    let totals = TaskReportTotals {
        runs: runs_total_of(&conversations, activity.as_ref()),
        agents: agents_total_of(&agents),
        background_calls: background_calls_total_of(&background_calls),
    };
    let known_line = activity.is_some().then_some(line.as_slice());
    let route = route_of(&stays, &input.swimlanes, known_line)?;
    let agent_token_source = if used_ledger(&input).is_some() {
        TaskReportAgentTokenSource::Ledger
    } else {
        TaskReportAgentTokenSource::Sessions
    };
    Ok(TaskReport {
        summary: input.summary,
        started_at,
        ended_at,
        route,
        activity,
        conversations,
        agents,
        agent_token_source,
        background_calls,
        totals,
        knowledge: input.knowledge.map(knowledge_of),
        summary_state: input.summary_state,
    })
}
