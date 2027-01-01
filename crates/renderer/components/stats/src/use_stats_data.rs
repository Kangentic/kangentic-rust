//! What the charts and the lists of the dashboard draw, worked out from the statistics.

use std::cmp::Ordering;
use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};
use kangentic_i18n::{DateForm, language_changes, t};
use kangentic_shared_domain::sessions::{
    SessionRow, is_command_terminal_session, is_design_agent_session, is_live_session_status,
    is_shell_pane_session,
};
use kangentic_shared_types::{
    CostSeriesPoint, Number, TokenSeriesPoint, UsageDashboardStats, UsageKpis, UsageStatsScopeKind,
};
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::reactive::{use_memo_with, use_store};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::usage_dashboard::{UsageDashboard, UsageMetricMode};
use kangentic_ui_utils_board::format::agent_display_name::agent_short_name;
use serde::{Deserialize, Serialize};

use super::dates;

/// How many entries of a breakdown have a color of their own. The rest is one "Other".
pub const MAX_DONUT_SLICES: usize = 6;

const CHART_SLOT_VARS: [&str; MAX_DONUT_SLICES] = [
    "--kng-chart-1",
    "--kng-chart-2",
    "--kng-chart-3",
    "--kng-chart-4",
    "--kng-chart-5",
    "--kng-chart-6",
];

/// The color of an entry that has no name.
pub const UNKNOWN_SLICE_VAR: &str = "--kng-fg-disabled";
/// The color of "Other".
pub const OTHER_SLICE_VAR: &str = "--kng-fg-faint";

const UNKNOWN_ID: &str = "(unknown)";
const OTHER_ID: &str = "__other__";
const HOUR_MS: f64 = 3_600_000.0;
const DAY_MS: f64 = 24.0 * HOUR_MS;

/// A time in milliseconds, and the value there.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TimePoint {
    pub x: f64,
    pub y: f64,
}

/// One entry of a breakdown: a part of its ring and a row of its list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DonutSlice {
    pub id: String,
    pub label: String,
    /// Tokens.
    pub value: f64,
    pub cost_usd: f64,
    /// The name of a CSS property, such as `--kng-chart-1`. Never a color.
    pub color_var: String,
}

/// One color of a stacked bar chart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelStackSeries {
    /// The name its values have in each [`ModelStackRow`].
    pub key: String,
    pub label: String,
    pub color_var: String,
}

/// One stacked bar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelStackRow {
    pub x: f64,
    pub label: String,
    #[serde(flatten)]
    pub values: IndexMap<String, f64>,
}

impl ModelStackRow {
    #[must_use]
    pub fn value(&self, key: &str) -> f64 {
        self.values.get(key).copied().unwrap_or(0.0)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ModelStack {
    pub series: Vec<ModelStackSeries>,
    pub rows: Vec<ModelStackRow>,
}

impl ModelStack {
    /// Whether no bar would show. There is a row for each bucket, also for a quiet one.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        let is_quiet =
            |row: &ModelStackRow| self.series.iter().all(|entry| row.value(&entry.key) == 0.0);
        self.rows.iter().all(is_quiet)
    }
}

/// A row of the statistics by model, by agent and the like.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BreakdownEntry {
    pub id: Option<String>,
    pub label: Option<String>,
    pub input_tokens: f64,
    pub output_tokens: f64,
    pub cost_usd: f64,
}

impl BreakdownEntry {
    fn tokens(&self) -> f64 {
        self.input_tokens + self.output_tokens
    }
}

/// The entries of a breakdown in the order they came, each with its color, and past six of them one "Other".
///
/// The colors go by that order and not by the entry. An entry with a cost and no tokens stays: its sessions are
/// from before the tokens were counted by turn. [`visible_slices`] hides it where tokens are shown.
#[must_use]
pub fn fold_breakdown_for_donut(
    entries: impl IntoIterator<Item = BreakdownEntry>,
) -> Vec<DonutSlice> {
    let mut head: Vec<_> = entries
        .into_iter()
        .filter(|entry| entry.tokens() > 0.0 || entry.cost_usd > 0.0)
        .collect();
    let tail = head.split_off(head.len().min(MAX_DONUT_SLICES));
    let mut slots = CHART_SLOT_VARS.into_iter();
    let mut slices: Vec<_> = head
        .into_iter()
        .map(|entry| {
            let value = entry.tokens();
            let (id, label, color_var) = match entry.id {
                None => (UNKNOWN_ID.to_owned(), t!("(unknown)"), UNKNOWN_SLICE_VAR),
                Some(id) => {
                    let label = entry.label.unwrap_or_else(|| id.clone());
                    (id, label, slots.next().unwrap_or(OTHER_SLICE_VAR))
                }
            };
            DonutSlice {
                id,
                label,
                value,
                cost_usd: entry.cost_usd,
                color_var: color_var.to_owned(),
            }
        })
        .collect();
    if !tail.is_empty() {
        slices.push(DonutSlice {
            id: OTHER_ID.to_owned(),
            label: t!("Other ({foldedCount})", foldedCount = tail.len()),
            value: tail.iter().fold(0.0, |sum, entry| {
                sum + entry.input_tokens + entry.output_tokens
            }),
            cost_usd: tail.iter().fold(0.0, |sum, entry| sum + entry.cost_usd),
            color_var: OTHER_SLICE_VAR.to_owned(),
        });
    }
    slices
}

fn turn_tokens(point: &TokenSeriesPoint) -> f64 {
    point.input_tokens.get() + point.output_tokens.get()
}

/// The cost or the tokens of a bucket.
fn turn_metric(point: &TokenSeriesPoint, metric: UsageMetricMode) -> f64 {
    match metric {
        UsageMetricMode::Cost => point.allocated_cost_usd.get(),
        UsageMetricMode::Tokens => turn_tokens(point),
    }
}

fn points(
    token_series: &[TokenSeriesPoint],
    value: impl Fn(&TokenSeriesPoint) -> f64,
) -> Vec<TimePoint> {
    let point = |point: &TokenSeriesPoint| TimePoint {
        x: point.bucket_start_ms.get(),
        y: value(point),
    };
    token_series.iter().map(point).collect()
}

/// The cost or the tokens of each bucket, as if it went on for an hour.
#[must_use]
pub fn derive_burn_rate_series(
    token_series: &[TokenSeriesPoint],
    bucket_size_ms: f64,
    metric: UsageMetricMode,
) -> Vec<TimePoint> {
    let per_hour = HOUR_MS / bucket_size_ms.max(1.0);
    points(token_series, |point| turn_metric(point, metric) * per_hour)
}

/// Stacked bars by model, with the colors of `slices`.
///
/// A model that is none of them goes to their "Other". Where they have none, it gets one more series, so that
/// no value is missing: a turn can have another model than its session, or none.
#[must_use]
pub fn derive_model_stack(
    cost_series: &[CostSeriesPoint],
    slices: &[DonutSlice],
    metric: UsageMetricMode,
    format_label: impl Fn(f64) -> String,
) -> ModelStack {
    const UNRANKED_KEY: &str = "stackUnranked";
    let mut series: Vec<_> = slices
        .iter()
        .enumerate()
        .map(|(index, slice)| ModelStackSeries {
            key: format!("stack{index}"),
            label: slice.label.clone(),
            color_var: slice.color_var.clone(),
        })
        .collect();
    // The last one with an id counts, as in a `Map`.
    let key_of = |id: &str| {
        let index = slices.iter().rposition(|slice| slice.id == id)?;
        Some(format!("stack{index}"))
    };
    let fallback = key_of(OTHER_ID).unwrap_or_else(|| UNRANKED_KEY.to_owned());
    let mut rows: Vec<_> = cost_series
        .iter()
        .map(|point| {
            let x = point.bucket_start_ms.get();
            let mut values: IndexMap<_, _> = series
                .iter()
                .map(|entry| (entry.key.clone(), 0.0))
                .collect();
            for model in &point.by_model {
                let value = match metric {
                    UsageMetricMode::Cost => model.cost_usd.get(),
                    UsageMetricMode::Tokens => model.input_tokens.get() + model.output_tokens.get(),
                };
                if value == 0.0 {
                    continue;
                }
                let key = key_of(model.model_id.as_deref().unwrap_or(UNKNOWN_ID));
                *values
                    .entry(key.unwrap_or_else(|| fallback.clone()))
                    .or_insert(0.0) += value;
            }
            ModelStackRow {
                x,
                label: format_label(x),
                values,
            }
        })
        .collect();
    if rows.iter().any(|row| row.values.contains_key(UNRANKED_KEY)) {
        series.push(ModelStackSeries {
            key: UNRANKED_KEY.to_owned(),
            label: t!("Other", context: "Usage statistics"),
            color_var: OTHER_SLICE_VAR.to_owned(),
        });
        for row in &mut rows {
            row.values.entry(UNRANKED_KEY.to_owned()).or_insert(0.0);
        }
    }
    ModelStack { series, rows }
}

/// How much of all input came from the cache, by bucket. A bucket with no input is left out, so that a quiet
/// hour does not draw a dip to zero.
#[must_use]
pub fn derive_cache_hit_rate_series(token_series: &[TokenSeriesPoint]) -> Vec<TimePoint> {
    let rate = |point: &TokenSeriesPoint| {
        let cached = point.cache_read_tokens.get();
        let all = cached + point.cache_creation_tokens.get() + point.input_tokens.get();
        (all > 0.0).then(|| TimePoint {
            x: point.bucket_start_ms.get(),
            y: cached / all,
        })
    };
    token_series.iter().filter_map(rate).collect()
}

/// The range of the chart's axis: what the points take, and some room on both sides, inside 0 to 1.
#[must_use]
pub fn fit_ratio_domain(points: &[TimePoint]) -> (f64, f64) {
    if points.is_empty() {
        return (0.0, 1.0);
    }
    let lowest = points
        .iter()
        .fold(1.0_f64, |lowest, point| lowest.min(point.y));
    let highest = points
        .iter()
        .fold(0.0_f64, |highest, point| highest.max(point.y));
    let padding = ((highest - lowest) * 0.25).max(0.01);
    ((lowest - padding).max(0.0), (highest + padding).min(1.0))
}

impl DonutSlice {
    /// Its cost or its tokens.
    #[must_use]
    pub fn shown(&self, by_cost: bool) -> f64 {
        if by_cost { self.cost_usd } else { self.value }
    }
}

/// The slices that have something of what is shown.
#[must_use]
pub fn visible_slices(slices: &[DonutSlice], by_cost: bool) -> Vec<DonutSlice> {
    let shown = slices.iter().filter(|slice| slice.shown(by_cost) > 0.0);
    shown.cloned().collect()
}

/// `(first, second) => second - first`
pub(crate) fn largest_first(first: f64, second: f64) -> Ordering {
    // Zero and minus zero are equal there.
    (second + 0.0).total_cmp(&(first + 0.0))
}

/// The slices with the largest first. Each keeps its color.
#[must_use]
pub fn rank_slices_by_metric(slices: &[DonutSlice], by_cost: bool) -> Vec<DonutSlice> {
    let mut ranked = slices.to_vec();
    ranked.sort_by(|first, second| largest_first(first.shown(by_cost), second.shown(by_cost)));
    ranked
}

/// What was used up to each bucket.
fn running_sum(values: impl Iterator<Item = (Number, f64)>) -> Vec<TimePoint> {
    let mut total = 0.0;
    let point = |(start, value): (Number, f64)| {
        total += value;
        TimePoint {
            x: start.get(),
            y: total,
        }
    };
    values.map(point).collect()
}

#[must_use]
pub fn derive_cumulative(
    cost_series: &[CostSeriesPoint],
    metric: UsageMetricMode,
) -> Vec<TimePoint> {
    running_sum(cost_series.iter().map(|point| {
        let value = match metric {
            UsageMetricMode::Cost => point.cost_usd.get(),
            UsageMetricMode::Tokens => point.input_tokens.get() + point.output_tokens.get(),
        };
        (point.bucket_start_ms, value)
    }))
}

/// The same for the live range, which has no `cost_series`.
#[must_use]
pub fn derive_cumulative_from_token_series(
    token_series: &[TokenSeriesPoint],
    metric: UsageMetricMode,
) -> Vec<TimePoint> {
    let of_bucket = |point: &TokenSeriesPoint| (point.bucket_start_ms, turn_metric(point, metric));
    running_sum(token_series.iter().map(of_bucket))
}

/// Stacked bars by what the tokens were for.
#[must_use]
pub fn derive_token_type_stack(
    token_series: &[TokenSeriesPoint],
    format_label: impl Fn(f64) -> String,
) -> ModelStack {
    // Cache write has the sixth color: the fourth is a green beside the green of the output.
    let parts = [
        (t!("Input", context: "Usage statistics"), CHART_SLOT_VARS[0]),
        (
            t!("Output", context: "Usage statistics"),
            CHART_SLOT_VARS[1],
        ),
        (t!("Cache read"), CHART_SLOT_VARS[2]),
        (t!("Cache write"), CHART_SLOT_VARS[5]),
    ];
    let series = parts.into_iter().enumerate();
    let series = series.map(|(index, (label, color_var))| ModelStackSeries {
        key: format!("stack{index}"),
        label,
        color_var: color_var.to_owned(),
    });
    let rows = token_series.iter().map(|point| {
        let x = point.bucket_start_ms.get();
        let values = [
            point.input_tokens,
            point.output_tokens,
            point.cache_read_tokens,
            point.cache_creation_tokens,
        ];
        let values = values.into_iter().enumerate();
        ModelStackRow {
            x,
            label: format_label(x),
            values: values
                .map(|(index, value)| (format!("stack{index}"), value.get()))
                .collect(),
        }
    });
    ModelStack {
        series: series.collect(),
        rows: rows.collect(),
    }
}

#[must_use]
pub fn derive_token_sparkline(token_series: &[TokenSeriesPoint]) -> Vec<TimePoint> {
    points(token_series, turn_tokens)
}

#[must_use]
pub fn derive_cost_sparkline(token_series: &[TokenSeriesPoint]) -> Vec<TimePoint> {
    points(token_series, |point| point.allocated_cost_usd.get())
}

/// How much more it is than before, 1 being twice as much. `None` where there was nothing before.
#[must_use]
pub fn delta_percent(current: f64, previous: Option<f64>) -> Option<f64> {
    let previous = previous.filter(|previous| *previous > 0.0)?;
    Some((current - previous) / previous)
}

/// The time or the day of a bucket, by how wide the buckets are.
#[must_use]
pub fn format_bucket_label(bucket_start_ms: f64, bucket_size_ms: f64, local: &LocalTime) -> String {
    let form = if bucket_size_ms < DAY_MS {
        DateForm::TwoDigitTime
    } else {
        DateForm::MonthDay
    };
    dates::write(bucket_start_ms, form, local)
}

/// What the Cost tile adds up.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayCost {
    pub is_live_period: bool,
    pub ledger_cost_usd: f64,
    /// What the ledger has of the running sessions, whose whole cost is in `live_overlay_cost_usd` too.
    pub live_ledger_baseline_cost_usd: f64,
    pub live_overlay_cost_usd: f64,
}

#[must_use]
pub fn resolve_display_cost(cost: DisplayCost) -> f64 {
    if cost.is_live_period {
        return cost.live_overlay_cost_usd;
    }
    cost.ledger_cost_usd - cost.live_ledger_baseline_cost_usd + cost.live_overlay_cost_usd
}

/// The four kinds of tokens. None is part of another.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenBuckets {
    pub fresh_input_tokens: f64,
    pub output_tokens: f64,
    pub cache_creation_tokens: f64,
    pub cache_read_tokens: f64,
    /// Without, the tile shows a dash and no zero.
    pub has_tokens: bool,
}

#[must_use]
pub fn resolve_token_buckets(kpis: Option<&UsageKpis>) -> TokenBuckets {
    let of = |count: fn(&UsageKpis) -> Number| kpis.map_or(0.0, |kpis| count(kpis).get());
    let fresh_input_tokens = of(|kpis| kpis.turn_input_tokens);
    let output_tokens = of(|kpis| kpis.turn_output_tokens);
    let cache_creation_tokens = of(|kpis| kpis.cache_creation_tokens);
    let cache_read_tokens = of(|kpis| kpis.cache_read_tokens);
    TokenBuckets {
        fresh_input_tokens,
        output_tokens,
        cache_creation_tokens,
        cache_read_tokens,
        has_tokens: fresh_input_tokens + output_tokens + cache_creation_tokens + cache_read_tokens
            > 0.0,
    }
}

/// How much of all input came from the cache, or `None` with no input.
#[must_use]
pub fn resolve_cache_read_share(buckets: &TokenBuckets) -> Option<f64> {
    let all =
        buckets.cache_read_tokens + buckets.cache_creation_tokens + buckets.fresh_input_tokens;
    (all > 0.0).then(|| buckets.cache_read_tokens / all)
}

/// The average over the sessions whose activity was measured, which are fewer than all sessions. `None` with
/// none of them.
#[must_use]
pub fn resolve_covered_average_ms(total_ms: f64, active_sessions_covered: f64) -> Option<f64> {
    (active_sessions_covered > 0.0).then(|| total_ms / active_sessions_covered)
}

/// Whose running sessions count.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveScope {
    pub include_live: bool,
    pub scope_kind: UsageStatsScopeKind,
    pub effective_project_id: Option<String>,
}

/// The running sessions whose use the tiles add. The core leaves the same ones out of what it already counted:
/// Command Terminals, shells and Design agents.
#[must_use]
pub fn select_live_session_ids<'a, Row: SessionRow + 'a>(
    sessions: impl IntoIterator<Item = &'a Row>,
    scope: &LiveScope,
) -> IndexSet<String> {
    if !scope.include_live {
        return IndexSet::new();
    }
    let project = scope.effective_project_id.as_deref();
    let project = project.filter(|_| scope.scope_kind == UsageStatsScopeKind::Project);
    let counts = |session: &&'a Row| {
        is_live_session_status(session.status())
            && !is_command_terminal_session(*session)
            && !is_shell_pane_session(*session)
            && !is_design_agent_session(*session)
            && project.is_none_or(|project| session.project_id() == project)
    };
    let counting = sessions.into_iter().filter(counts);
    counting.map(|session| session.id().to_owned()).collect()
}

/// All that the charts draw of one answer of the core.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatsDerivedData {
    #[serde(skip)]
    pub payload: Option<Shared<UsageDashboardStats>>,
    pub burn_rate: Vec<TimePoint>,
    /// By model, from what the sessions cost.
    pub model_stack: ModelStack,
    /// By model, from the turns.
    pub token_model_stack: ModelStack,
    pub cache_hit_rate: Vec<TimePoint>,
    pub cache_hit_rate_domain: (f64, f64),
    pub cumulative: Vec<TimePoint>,
    pub cumulative_from_tokens: Vec<TimePoint>,
    pub token_type_stack: ModelStack,
    pub token_sparkline: Vec<TimePoint>,
    pub cost_sparkline: Vec<TimePoint>,
    pub by_model_slices: Vec<DonutSlice>,
    pub by_agent_slices: Vec<DonutSlice>,
    pub by_effort_slices: Vec<DonutSlice>,
    /// Has no costs: what a session cost covers its subagents already.
    pub by_subagent_slices: Vec<DonutSlice>,
}

impl Default for StatsDerivedData {
    fn default() -> Self {
        Self {
            payload: None,
            burn_rate: Vec::new(),
            model_stack: ModelStack::default(),
            token_model_stack: ModelStack::default(),
            cache_hit_rate: Vec::new(),
            cache_hit_rate_domain: (0.0, 1.0),
            cumulative: Vec::new(),
            cumulative_from_tokens: Vec::new(),
            token_type_stack: ModelStack::default(),
            token_sparkline: Vec::new(),
            cost_sparkline: Vec::new(),
            by_model_slices: Vec::new(),
            by_agent_slices: Vec::new(),
            by_effort_slices: Vec::new(),
            by_subagent_slices: Vec::new(),
        }
    }
}

impl StatsDerivedData {
    #[must_use]
    pub fn new(
        payload: &Shared<UsageDashboardStats>,
        metric: UsageMetricMode,
        local: &LocalTime,
    ) -> Self {
        let bucket_size_ms = payload.bucket_size_ms.get();
        let cost_bucket_size_ms = payload.cost_bucket_size_ms.get();
        let by_turn = |start: f64| format_bucket_label(start, bucket_size_ms, local);
        let turns = payload.token_series.as_slice();
        let cache_hit_rate = derive_cache_hit_rate_series(turns);
        let by_model = payload.by_model.iter().map(|model| BreakdownEntry {
            id: model.model_id.clone(),
            label: model
                .model_display_name
                .clone()
                .or_else(|| model.model_id.clone()),
            input_tokens: model.input_tokens.get(),
            output_tokens: model.output_tokens.get(),
            cost_usd: model.cost_usd.get(),
        });
        let by_model_slices = fold_breakdown_for_donut(by_model);
        let by_agent = payload.by_agent.iter().map(|agent| BreakdownEntry {
            id: agent.agent.clone(),
            label: agent.agent.as_deref().map(|id| agent_short_name(Some(id))),
            input_tokens: agent.input_tokens.get(),
            output_tokens: agent.output_tokens.get(),
            cost_usd: agent.cost_usd.get(),
        });
        // No effort is the agent's own, which is an entry like the others and not an unknown one.
        let by_effort = payload.by_effort.iter().map(|effort| BreakdownEntry {
            id: Some(
                effort
                    .effort
                    .clone()
                    .unwrap_or_else(|| "(default)".to_owned()),
            ),
            label: Some(effort.effort.clone().unwrap_or_else(|| t!("(default)"))),
            input_tokens: effort.input_tokens.get(),
            output_tokens: effort.output_tokens.get(),
            cost_usd: effort.cost_usd.get(),
        });
        let by_subagent = payload.by_subagent_type.iter().map(|row| BreakdownEntry {
            id: row.agent_type.clone(),
            label: row.agent_type.clone(),
            input_tokens: row.input_tokens.get(),
            output_tokens: row.output_tokens.get(),
            cost_usd: 0.0,
        });
        Self {
            burn_rate: derive_burn_rate_series(turns, bucket_size_ms, metric),
            model_stack: derive_model_stack(
                &payload.cost_series,
                &by_model_slices,
                metric,
                |start| format_bucket_label(start, cost_bucket_size_ms, local),
            ),
            token_model_stack: derive_model_stack(
                payload.token_model_series.as_deref().unwrap_or_default(),
                &by_model_slices,
                UsageMetricMode::Tokens,
                by_turn,
            ),
            cache_hit_rate_domain: fit_ratio_domain(&cache_hit_rate),
            cache_hit_rate,
            cumulative: derive_cumulative(&payload.cost_series, metric),
            cumulative_from_tokens: derive_cumulative_from_token_series(turns, metric),
            token_type_stack: derive_token_type_stack(turns, by_turn),
            token_sparkline: derive_token_sparkline(turns),
            cost_sparkline: derive_cost_sparkline(turns),
            by_model_slices,
            by_agent_slices: fold_breakdown_for_donut(by_agent),
            by_effort_slices: fold_breakdown_for_donut(by_effort),
            by_subagent_slices: fold_breakdown_for_donut(by_subagent),
            payload: Some(payload.clone()),
        }
    }
}

/// What the charts draw of the range that is shown, worked out once for each answer of the core.
#[must_use]
pub fn use_stats_data(dashboard: &UsageDashboard, metric: UsageMetricMode) -> Rc<StatsDerivedData> {
    let payload = use_store(dashboard.store(), |state| {
        let entry = state.cache.get(state.active_key.as_ref()?)?;
        Some(entry.payload.clone())
    });
    // The labels are in the language they were made in.
    use_memo_with(
        (payload, metric, language_changes()),
        |(payload, metric, _)| {
            let data = payload
                .as_ref()
                .map(|payload| StatsDerivedData::new(payload, *metric, &LocalTime::now()));
            Rc::new(data.unwrap_or_default())
        },
    )
}
