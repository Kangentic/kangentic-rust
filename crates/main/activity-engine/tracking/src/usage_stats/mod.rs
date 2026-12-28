//! The usage totals: `src/main/usage-stats/`.

mod background_usage;
mod bucketing;
mod design_agent_usage;
mod leg_deltas;
mod period_cutoff;
mod project_usage_reader;
mod service;
mod tool_call_totals;

pub use background_usage::fold_background_usage;
pub use bucketing::{
    ALL_TIME_DAILY_MAX_DAYS, BucketKinds, COST_GROUP_MS, ChartBucketKind, LIVE_WINDOW_MS, MAX_SERIES_POINTS,
    ResolvedBucketing, TURN_GROUP_MS, add_activity_totals, bucket_start_for, build_agent_breakdown,
    build_bucket_starts, build_effort_breakdown, build_model_breakdown, compute_kpis, fold_cost_series,
    fold_token_model_series, fold_token_series, merge_subagent_totals, merge_usage_totals, next_bucket_start,
    resolve_all_time_bucket_kinds, resolve_bucketing, resolve_previous_window,
};
pub use design_agent_usage::fold_design_agent_usage;
pub use leg_deltas::{LegReading, LegShare, leg_deltas};
pub use period_cutoff::compute_period_cutoff;
pub use project_usage_reader::{
    BackgroundCallGroupRow, DesignAgentGroupRow, GroupedTurnUsageRow, RepresentedSums, UsageCostGroupRow,
    UsageReadError, UsageReader, UsageRollupRow, UsageWindow, UsageWindowTotals,
};
pub use service::{UsageProject, UsageStatsError, UsageStatsHost, UsageStatsRequest, UsageStatsService};
pub(crate) use tool_call_totals::sort_by_calls;
pub use tool_call_totals::{ToolCallTotals, merge_tool_breakdowns, sum_tool_result_tokens};
