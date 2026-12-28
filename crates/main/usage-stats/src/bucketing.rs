//! The buckets of the usage charts, and the sums over them.
//!
//! The rows come in groups of 5 or 15 minutes, counted in UTC. Every zone's offset is a multiple of 15
//! minutes, so a group always falls into one local hour, day and week whole.

use std::cmp::Ordering;
use std::collections::HashMap;

use indexmap::IndexMap;
use jiff::tz::TimeZone;
use kangentic_shared_domain::agent::{base_model_label, parse_model_id};
use kangentic_shared_types::{
    AgentUsageBreakdown, CostSeriesModelSlice, CostSeriesPoint, EffortUsageBreakdown,
    ModelUsageBreakdown, Number, SubagentUsageTotals, TokenSeriesPoint, UsageKpis, UsageTimePeriod,
};
use serde::{Deserialize, Serialize};

use super::period_cutoff::compute_period_cutoff;
use super::project_usage_reader::{
    GroupedTurnUsageRow, UsageCostGroupRow, UsageRollupRow, UsageWindow, UsageWindowTotals,
};
use kangentic_activity_tracking::ActivityTotals;
use kangentic_activity_tracking::local_time::{InvalidTime, LocalTime, iso_text, parse_date};

pub const TURN_GROUP_MS: f64 = 5.0 * 60_000.0;
pub const COST_GROUP_MS: f64 = 15.0 * 60_000.0;
pub const LIVE_WINDOW_MS: f64 = 120.0 * 60_000.0;
/// A longer series loses its oldest points.
pub const MAX_SERIES_POINTS: usize = 400;
/// All time is shown by day up to this many days, and by week from there on.
pub const ALL_TIME_DAILY_MAX_DAYS: f64 = 90.0;

const HARD_ITERATION_CAP: usize = 100_000;
const HOUR_MS: f64 = 60.0 * 60_000.0;
const DAY_MS: f64 = 24.0 * HOUR_MS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChartBucketKind {
    FiveMinutes,
    HalfHour,
    Hour,
    Day,
    Week,
}

impl ChartBucketKind {
    /// The bucket's length on a day the clocks do not change.
    #[must_use]
    pub const fn nominal_ms(self) -> f64 {
        match self {
            Self::FiveMinutes => TURN_GROUP_MS,
            Self::HalfHour => 30.0 * 60_000.0,
            Self::Hour => HOUR_MS,
            Self::Day => DAY_MS,
            Self::Week => 7.0 * DAY_MS,
        }
    }

    const fn is_utc_grid(self) -> bool {
        matches!(self, Self::FiveMinutes | Self::HalfHour)
    }
}

/// The buckets of the two charts. The cost chart has none shorter than an hour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BucketKinds {
    pub token_bucket_kind: ChartBucketKind,
    pub cost_bucket_kind: ChartBucketKind,
}

/// Where a period of the usage page starts, and its buckets.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedBucketing {
    pub period: UsageTimePeriod,
    pub since_iso: Option<String>,
    pub since_ms: Option<Number>,
    #[serde(flatten)]
    pub kinds: BucketKinds,
}

/// # Errors
/// When `now_ms` is no valid time.
pub fn resolve_bucketing(
    period: UsageTimePeriod,
    now_ms: f64,
    zone: &TimeZone,
) -> Result<ResolvedBucketing, InvalidTime> {
    use ChartBucketKind::{Day, FiveMinutes, HalfHour, Hour, Week};
    let (since_iso, token_bucket_kind, cost_bucket_kind) = match period {
        UsageTimePeriod::Live => {
            let since_ms = ((now_ms - LIVE_WINDOW_MS) / TURN_GROUP_MS).floor() * TURN_GROUP_MS;
            (Some(iso_text(since_ms)?), FiveMinutes, Day)
        }
        UsageTimePeriod::Today => (compute_period_cutoff(period, now_ms, zone), HalfHour, Hour),
        UsageTimePeriod::Week | UsageTimePeriod::Month => {
            (compute_period_cutoff(period, now_ms, zone), Day, Day)
        }
        UsageTimePeriod::All => (None, Week, Week),
    };
    Ok(ResolvedBucketing {
        period,
        since_ms: since_iso.as_deref().map(|iso| parse_date(iso, zone).into()),
        since_iso,
        kinds: BucketKinds {
            token_bucket_kind,
            cost_bucket_kind,
        },
    })
}

/// The window of the same kind that ends where the current one starts: yesterday, last week, last month, or
/// the two hours before. All time has none.
///
/// # Errors
/// When the current start is no valid time.
pub fn resolve_previous_window(
    period: UsageTimePeriod,
    current_start_ms: f64,
    is_drill: bool,
    zone: &TimeZone,
) -> Result<Option<UsageWindow>, InvalidTime> {
    let start = LocalTime::new(current_start_ms, zone);
    let local = |of: fn(&LocalTime) -> f64| start.as_ref().map_or(f64::NAN, of);
    let previous_start_ms = match period {
        _ if is_drill => local(|start| start.day_plus(-1)),
        UsageTimePeriod::Today => local(|start| start.day_plus(-1)),
        UsageTimePeriod::Live => current_start_ms - LIVE_WINDOW_MS,
        UsageTimePeriod::Week => local(|start| start.day_plus(-7)),
        UsageTimePeriod::Month => local(|start| start.month_plus(-1)),
        UsageTimePeriod::All => return Ok(None),
    };
    bounded_window(previous_start_ms, current_start_ms).map(Some)
}

/// The window between two times.
pub(super) fn bounded_window(since_ms: f64, until_ms: f64) -> Result<UsageWindow, InvalidTime> {
    Ok(UsageWindow {
        since_iso: Some(iso_text(since_ms)?),
        until_iso: Some(iso_text(until_ms)?),
        since_ms: Some(since_ms.into()),
        until_ms: Some(until_ms.into()),
    })
}

/// The buckets of all time and of a window the user chose, which depend on its length.
#[must_use]
pub fn resolve_all_time_bucket_kinds(range_start_ms: f64, range_end_ms: f64) -> BucketKinds {
    let span_days = (range_end_ms - range_start_ms).max(0.0) / DAY_MS;
    let kind = if span_days <= ALL_TIME_DAILY_MAX_DAYS {
        ChartBucketKind::Day
    } else {
        ChartBucketKind::Week
    };
    BucketKinds {
        token_bucket_kind: kind,
        cost_bucket_kind: kind,
    }
}

/// The start of the bucket a moment is in. A week starts on Monday.
#[must_use]
pub fn bucket_start_for(epoch_ms: f64, kind: ChartBucketKind, zone: &TimeZone) -> f64 {
    if kind.is_utc_grid() {
        let grid_ms = kind.nominal_ms();
        return (epoch_ms / grid_ms).floor() * grid_ms;
    }
    LocalTime::new(epoch_ms, zone).map_or(f64::NAN, |moment| match kind {
        ChartBucketKind::Hour => moment.hour_plus(0),
        ChartBucketKind::Week => moment.day_plus(-moment.days_from_monday()),
        _ => moment.day_plus(0),
    })
}

/// The start of the bucket after the one that starts at `start_ms`. A day the clocks change on is longer or
/// shorter than the others.
#[must_use]
pub fn next_bucket_start(start_ms: f64, kind: ChartBucketKind, zone: &TimeZone) -> f64 {
    if kind.is_utc_grid() {
        return start_ms + kind.nominal_ms();
    }
    LocalTime::new(start_ms, zone).map_or(f64::NAN, |start| match kind {
        ChartBucketKind::Hour => start.hour_plus(1),
        ChartBucketKind::Week => start.day_plus(7),
        _ => start.day_plus(1),
    })
}

/// The starts of all buckets of a range, oldest first.
#[must_use]
pub fn build_bucket_starts(
    range_start_ms: f64,
    range_end_ms: f64,
    kind: ChartBucketKind,
    zone: &TimeZone,
) -> Vec<f64> {
    let mut starts = Vec::new();
    let mut cursor = bucket_start_for(range_start_ms.min(range_end_ms), kind, zone);
    while cursor < range_end_ms && starts.len() < HARD_ITERATION_CAP {
        starts.push(cursor);
        cursor = next_bucket_start(cursor, kind, zone);
    }
    let dropped = starts.len().saturating_sub(MAX_SERIES_POINTS);
    starts.split_off(dropped)
}

/// Finds the point of a series that a row belongs to.
struct Buckets<'zone> {
    index_by_start: HashMap<u64, usize>,
    kind: ChartBucketKind,
    zone: &'zone TimeZone,
}

impl<'zone> Buckets<'zone> {
    fn new(starts: &[f64], kind: ChartBucketKind, zone: &'zone TimeZone) -> Self {
        let indexes = starts
            .iter()
            .enumerate()
            .map(|(index, start)| (start.to_bits(), index));
        Self {
            index_by_start: indexes.collect(),
            kind,
            zone,
        }
    }

    fn index_of(&self, group_start_ms: Number) -> Option<usize> {
        let start = bucket_start_for(group_start_ms.get(), self.kind, self.zone);
        self.index_by_start.get(&start.to_bits()).copied()
    }
}

/// The tokens of each bucket. A turn outside of them is left out.
#[must_use]
pub fn fold_token_series(
    groups: &[GroupedTurnUsageRow],
    starts: &[f64],
    kind: ChartBucketKind,
    zone: &TimeZone,
) -> Vec<TokenSeriesPoint> {
    let buckets = Buckets::new(starts, kind, zone);
    let empty = |start: &f64| TokenSeriesPoint {
        bucket_start_ms: (*start).into(),
        input_tokens: Number::ZERO,
        output_tokens: Number::ZERO,
        cache_creation_tokens: Number::ZERO,
        cache_read_tokens: Number::ZERO,
        allocated_cost_usd: Number::ZERO,
        turn_count: Number::ZERO,
    };
    let mut points: Vec<TokenSeriesPoint> = starts.iter().map(empty).collect();
    for group in groups {
        let Some(index) = buckets.index_of(group.bucket_start_ms) else {
            continue;
        };
        let point = &mut points[index];
        point.input_tokens += group.input_tokens;
        point.output_tokens += group.output_tokens;
        point.cache_creation_tokens += group.cache_creation_tokens;
        point.cache_read_tokens += group.cache_read_tokens;
        point.allocated_cost_usd += group.allocated_cost_usd;
        point.turn_count += group.turn_count;
    }
    points
}

/// The cost of each bucket, and of each model in it. A session outside of them is left out.
#[must_use]
pub fn fold_cost_series(
    cost_groups: &[UsageCostGroupRow],
    starts: &[f64],
    kind: ChartBucketKind,
    zone: &TimeZone,
) -> Vec<CostSeriesPoint> {
    let buckets = Buckets::new(starts, kind, zone);
    let empty = |start: &f64| CostSeriesPoint {
        bucket_start_ms: (*start).into(),
        cost_usd: Number::ZERO,
        input_tokens: Number::ZERO,
        output_tokens: Number::ZERO,
        session_count: Number::ZERO,
        by_model: Vec::new(),
    };
    let mut points: Vec<CostSeriesPoint> = starts.iter().map(empty).collect();
    for group in cost_groups {
        let Some(index) = buckets.index_of(group.bucket_start_ms) else {
            continue;
        };
        let point = &mut points[index];
        point.cost_usd += group.cost_usd;
        point.input_tokens += group.input_tokens;
        point.output_tokens += group.output_tokens;
        point.session_count += group.session_count;
        let model_id = base_id(group.model_id.as_deref());
        let slice = slice_of(&mut point.by_model, model_id);
        slice.cost_usd += group.cost_usd;
        slice.input_tokens += group.input_tokens;
        slice.output_tokens += group.output_tokens;
    }
    points
}

/// The model's slice, which is new at the end when there is none.
fn slice_of(
    slices: &mut Vec<CostSeriesModelSlice>,
    model_id: Option<String>,
) -> &mut CostSeriesModelSlice {
    let wanted = model_id.as_deref().unwrap_or_default();
    let index = slices
        .iter()
        .position(|slice| slice.model_id.as_deref().unwrap_or_default() == wanted)
        .unwrap_or(slices.len());
    if index == slices.len() {
        slices.push(CostSeriesModelSlice {
            model_id,
            cost_usd: Number::ZERO,
            input_tokens: Number::ZERO,
            output_tokens: Number::ZERO,
        });
    }
    &mut slices[index]
}

pub(super) fn base_id(model_id: Option<&str>) -> Option<String> {
    model_id.map(|model_id| parse_model_id(model_id).base_id)
}

/// The tokens of each bucket by model, in the form of the cost series with no cost.
#[must_use]
pub fn fold_token_model_series(
    groups: &[GroupedTurnUsageRow],
    starts: &[f64],
    kind: ChartBucketKind,
    zone: &TimeZone,
) -> Vec<CostSeriesPoint> {
    let as_cost_group = |group: &GroupedTurnUsageRow| UsageCostGroupRow {
        bucket_start_ms: group.bucket_start_ms,
        model_id: group.model_id.clone(),
        input_tokens: group.input_tokens,
        output_tokens: group.output_tokens,
        ..UsageCostGroupRow::default()
    };
    let groups: Vec<UsageCostGroupRow> = groups.iter().map(as_cost_group).collect();
    fold_cost_series(&groups, starts, kind, zone)
}

/// The totals of several projects as one.
#[must_use]
pub fn merge_usage_totals(totals_list: &[UsageWindowTotals]) -> UsageWindowTotals {
    let mut merged = UsageWindowTotals::default();
    for totals in totals_list {
        merged.session_count += totals.session_count;
        merged.total_cost_usd += totals.total_cost_usd;
        merged.total_input_tokens += totals.total_input_tokens;
        merged.total_output_tokens += totals.total_output_tokens;
        merged.tool_call_count += totals.tool_call_count;
        merged.lines_added += totals.lines_added;
        merged.lines_removed += totals.lines_removed;
        merged.files_changed += totals.files_changed;
        merged.compaction_count += totals.compaction_count;
        merged.total_duration_ms += totals.total_duration_ms;
        merged.cost_known_count += totals.cost_known_count;
    }
    let starts = totals_list
        .iter()
        .filter_map(|totals| totals.min_session_started_at.as_ref());
    merged.min_session_started_at = starts.min().cloned();
    let ends = totals_list
        .iter()
        .filter_map(|totals| totals.max_session_started_at.as_ref());
    merged.max_session_started_at = ends.max().cloned();
    merged
}

pub fn add_activity_totals(total: &mut ActivityTotals, addend: ActivityTotals) {
    total.active_ms += addend.active_ms;
    total.waiting_ms += addend.waiting_ms;
    total.sessions_covered += addend.sessions_covered;
}

/// The numbers at the top of the usage page. The rates count the main threads only, over at least a minute,
/// and a window without a session has none.
#[must_use]
pub fn compute_kpis(
    totals: &UsageWindowTotals,
    groups: &[GroupedTurnUsageRow],
    elapsed_ms: f64,
    subagent_totals: &[SubagentUsageTotals],
    activity_totals: ActivityTotals,
) -> UsageKpis {
    let turns = |of: fn(&GroupedTurnUsageRow) -> Number| groups.iter().map(of).sum::<Number>();
    let subagents =
        |of: fn(&SubagentUsageTotals) -> Number| subagent_totals.iter().map(of).sum::<Number>();
    let cost_known = totals.cost_known_count > 0.0;
    let turn_input_tokens = turns(|group| group.input_tokens);
    let turn_output_tokens = turns(|group| group.output_tokens);
    let elapsed_hours = Number::new(elapsed_ms.max(60_000.0) / HOUR_MS);
    let has_window_data = totals.session_count > 0.0;
    UsageKpis {
        total_cost_usd: totals.total_cost_usd,
        cost_known,
        total_input_tokens: totals.total_input_tokens,
        total_output_tokens: totals.total_output_tokens,
        total_tokens: totals.total_input_tokens + totals.total_output_tokens,
        session_count: totals.session_count,
        tool_call_count: totals.tool_call_count,
        lines_added: totals.lines_added,
        lines_removed: totals.lines_removed,
        files_changed: totals.files_changed,
        compaction_count: totals.compaction_count,
        total_duration_ms: totals.total_duration_ms,
        active_ms: activity_totals.active_ms,
        waiting_ms: activity_totals.waiting_ms,
        active_sessions_covered: activity_totals.sessions_covered,
        turn_input_tokens,
        turn_output_tokens,
        cache_creation_tokens: turns(|group| group.cache_creation_tokens),
        cache_read_tokens: turns(|group| group.cache_read_tokens),
        subagent_input_tokens: subagents(|row| row.input_tokens),
        subagent_output_tokens: subagents(|row| row.output_tokens),
        subagent_cache_creation_tokens: subagents(|row| row.cache_creation_tokens),
        subagent_cache_read_tokens: subagents(|row| row.cache_read_tokens),
        subagent_turn_count: subagents(|row| row.turn_count),
        subagent_count: subagents(|row| row.subagent_count),
        subagent_nested_count: subagents(|row| row.nested_subagent_count),
        burn_rate_tokens_per_hour: has_window_data
            .then(|| (turn_input_tokens + turn_output_tokens) / elapsed_hours),
        burn_rate_usd_per_hour: (has_window_data && cost_known)
            .then(|| totals.total_cost_usd / elapsed_hours),
    }
}

pub(super) fn most_first(first: Number, second: Number) -> Ordering {
    second.get().total_cmp(&first.get())
}

/// One row for each kind of subagent over several projects, most cache read first.
#[must_use]
pub fn merge_subagent_totals(per_project: &[Vec<SubagentUsageTotals>]) -> Vec<SubagentUsageTotals> {
    let mut by_type: IndexMap<Option<&str>, SubagentUsageTotals> = IndexMap::new();
    for row in per_project.iter().flatten() {
        let Some(merged) = by_type.get_mut(&row.agent_type.as_deref()) else {
            by_type.insert(row.agent_type.as_deref(), row.clone());
            continue;
        };
        merged.input_tokens += row.input_tokens;
        merged.output_tokens += row.output_tokens;
        merged.cache_creation_tokens += row.cache_creation_tokens;
        merged.cache_read_tokens += row.cache_read_tokens;
        merged.turn_count += row.turn_count;
        merged.subagent_count += row.subagent_count;
        merged.nested_turn_count += row.nested_turn_count;
        merged.nested_subagent_count += row.nested_subagent_count;
        merged.max_spawn_depth = match (merged.max_spawn_depth, row.max_spawn_depth) {
            (Some(known), Some(depth)) if depth > known => Some(depth),
            (known, depth) => known.or(depth),
        };
    }
    let mut rows: Vec<SubagentUsageTotals> = by_type.into_values().collect();
    rows.sort_by(|left, right| {
        most_first(left.cache_read_tokens, right.cache_read_tokens)
            .then_with(|| most_first(left.output_tokens, right.output_tokens))
    });
    rows
}

#[derive(Default)]
struct BreakdownSums {
    input_tokens: Number,
    output_tokens: Number,
    cost_usd: Number,
    session_count: Number,
}

/// Sums the rows by a text of theirs, most tokens first. A missing text and an empty one are one group, under
/// what its first row had. `name` gives the group more facts from its first row.
fn break_down<Name>(
    rollup_rows: &[UsageRollupRow],
    name: impl Fn(&UsageRollupRow) -> (Option<String>, Name),
) -> Vec<(Option<String>, Name, BreakdownSums)> {
    let mut by_key: IndexMap<String, (Option<String>, Name, BreakdownSums)> = IndexMap::new();
    for row in rollup_rows {
        let (id, name) = name(row);
        let (_, _, sums) = by_key
            .entry(id.clone().unwrap_or_default())
            .or_insert_with(|| (id, name, BreakdownSums::default()));
        sums.input_tokens += row.input_tokens;
        sums.output_tokens += row.output_tokens;
        sums.cost_usd += row.cost_usd;
        sums.session_count += row.session_count;
    }
    let mut groups: Vec<_> = by_key.into_values().collect();
    let tokens = |sums: &BreakdownSums| sums.input_tokens + sums.output_tokens;
    groups.sort_by(|(_, _, first), (_, _, second)| most_first(tokens(first), tokens(second)));
    groups
}

/// The usage of each model, without its date and its context size.
#[must_use]
pub fn build_model_breakdown(rollup_rows: &[UsageRollupRow]) -> Vec<ModelUsageBreakdown> {
    let name = |row: &UsageRollupRow| {
        let model_id = base_id(row.model_id.as_deref());
        let label = model_id
            .as_deref()
            .map(|base_id| base_model_label(row.model_display_name.as_deref(), base_id));
        (model_id, label)
    };
    let groups = break_down(rollup_rows, name).into_iter();
    groups
        .map(|(model_id, model_display_name, sums)| ModelUsageBreakdown {
            model_id,
            model_display_name,
            input_tokens: sums.input_tokens,
            output_tokens: sums.output_tokens,
            cost_usd: sums.cost_usd,
            session_count: sums.session_count,
        })
        .collect()
}

#[must_use]
pub fn build_agent_breakdown(rollup_rows: &[UsageRollupRow]) -> Vec<AgentUsageBreakdown> {
    let groups = break_down(rollup_rows, |row| (row.agent.clone(), ())).into_iter();
    groups
        .map(|(agent, (), sums)| AgentUsageBreakdown {
            agent,
            input_tokens: sums.input_tokens,
            output_tokens: sums.output_tokens,
            cost_usd: sums.cost_usd,
            session_count: sums.session_count,
        })
        .collect()
}

#[must_use]
pub fn build_effort_breakdown(rollup_rows: &[UsageRollupRow]) -> Vec<EffortUsageBreakdown> {
    let groups = break_down(rollup_rows, |row| (row.effort.clone(), ())).into_iter();
    groups
        .map(|(effort, (), sums)| EffortUsageBreakdown {
            effort,
            input_tokens: sums.input_tokens,
            output_tokens: sums.output_tokens,
            cost_usd: sums.cost_usd,
            session_count: sums.session_count,
        })
        .collect()
}
