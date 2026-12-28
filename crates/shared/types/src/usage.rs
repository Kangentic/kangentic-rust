//! Usage, cost and rate limits.

use serde::{Deserialize, Serialize};

use crate::json::required;
use crate::text_enum::string_enum;
use crate::{BackgroundCallJob, Number, OrUnknown, PerToolStat, SubagentUsageTotals};

string_enum! {
    pub enum RateLimitWindowIconKind {
        Session = "session",
        Period = "period",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RateLimitWindow {
    /// Stable adapter-defined key, e.g. 'five-hour', 'seven-day'.
    pub id: String,
    /// Human-readable label, e.g. '5h session', '7d weekly'.
    pub label: String,
    /// Renderer maps this to a Lucide icon.
    pub icon_kind: OrUnknown<RateLimitWindowIconKind>,
    /// 0-100, clamped by the adapter.
    pub used_percentage: Number,
    /// Unix epoch seconds.
    pub resets_at: Number,
    /// The adapter whose session reported the window (`AgentAdapter.name`), stamped by main as the
    /// report arrives, never by an adapter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// The agent account the reporting session ran on (task #1057), stamped by main beside `agent`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    /// Total window length in seconds, when the provider's window has a fixed duration.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_duration_seconds: Option<Number>,
    /// Reset generation, stamped by main's `RateLimitLedger` and never by an adapter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generation: Option<Number>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUsageContextWindow {
    pub used_percentage: Number,
    pub used_tokens: Number,
    pub cache_tokens: Number,
    pub total_input_tokens: Number,
    pub total_output_tokens: Number,
    pub context_window_size: Number,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUsageCost {
    pub total_cost_usd: Number,
    pub total_duration_ms: Number,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUsageModel {
    pub id: String,
    pub display_name: String,
    /// Effort level the agent reports it is RUNNING AT, from its live telemetry (Claude's
    /// status.json `effort.level`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// True when this model block came from a live agent telemetry snapshot.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reported_by_agent: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUsage {
    pub context_window: SessionUsageContextWindow,
    pub cost: SessionUsageCost,
    pub model: SessionUsageModel,
    /// Agent-reported session ID (from status.json).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    /// Absolute path to the agent's own cumulative transcript (Claude's session JSONL, surfaced
    /// from status.json `transcript_path`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transcript_path: Option<String>,
    /// Optional plan/usage windows reported by the agent (e.g. Claude's 5h session and 7d weekly).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rate_limits: Option<Vec<RateLimitWindow>>,
    /// Cumulative count of completed tool calls for the session across its runs: this run's, from
    /// the main-process accumulator, plus its earlier records' (every resume is a new record).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_count: Option<Number>,
    /// A conversation id the status write names that main adopts only as a first capture: while the
    /// session holds no agent session id, never as a change to one it holds (capture source
    /// `status_first`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_capture_session_id: Option<String>,
}

/// Cumulative lifetime token usage for a session, parsed from the agent's own transcript.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptUsage {
    pub input_tokens: Number,
    pub output_tokens: Number,
}

/// Cumulative tool-call count + per-tool breakdown parsed from an agent's own transcript.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptToolCounts {
    pub tool_call_count: Number,
    pub tool_breakdown: Vec<PerToolStat>,
}

string_enum! {
    pub enum UsageTimePeriod {
        Live = "live",
        Today = "today",
        Week = "week",
        Month = "month",
        All = "all",
    }
}

/// Which projects a dashboard-stats query aggregates over.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum UsageStatsScope {
    Project { project_id: String },
    All,
}

string_enum! {
    pub enum UsageStatsScopeKind {
        Project = "project",
        All = "all",
    }
}

/// Drill-down to a single local day (clicking a day in a dashboard chart).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageDayDrill {
    /// Any epoch ms within the target local day (normalized server-side).
    pub day_start_ms: Number,
}

/// User-defined bounded window (the "Custom" range picker; month granularity in v1).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageCustomWindow {
    /// Inclusive local start (epoch ms; first-of-month local midnight in v1).
    pub since_ms: Number,
    /// Exclusive local end (epoch ms; first of the month AFTER the To month).
    pub until_ms: Number,
}

/// KPI totals for the usage dashboard.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageKpis {
    pub total_cost_usd: Number,
    /// True when at least one session in range reported a non-zero cost.
    pub cost_known: bool,
    pub total_input_tokens: Number,
    pub total_output_tokens: Number,
    /// Convenience: input + output.
    pub total_tokens: Number,
    pub session_count: Number,
    pub tool_call_count: Number,
    pub lines_added: Number,
    pub lines_removed: Number,
    pub files_changed: Number,
    pub compaction_count: Number,
    pub total_duration_ms: Number,
    /// Milliseconds the agent was actually WORKING in this window, from the activity-interval
    /// ledger, and how many sessions that ledger covers here.
    pub active_ms: Number,
    /// Milliseconds the agent waited on you (idle, approvals included), over the same sessions.
    pub waiting_ms: Number,
    pub active_sessions_covered: Number,
    /// Turn-derived totals (conversation_turn_usage; true per-turn tokens).
    pub turn_input_tokens: Number,
    pub turn_output_tokens: Number,
    pub cache_creation_tokens: Number,
    pub cache_read_tokens: Number,
    /// Subagent-derived totals (conversation_turn_usage rows with a non-null subagent_id).
    pub subagent_input_tokens: Number,
    pub subagent_output_tokens: Number,
    pub subagent_cache_creation_tokens: Number,
    pub subagent_cache_read_tokens: Number,
    pub subagent_turn_count: Number,
    /// Distinct subagents that ran in the window.
    pub subagent_count: Number,
    /// Of those, how many were spawned BY another subagent rather than by the driver.
    pub subagent_nested_count: Number,
    /// Main-thread turn tokens over the whole selected range, idle time included.
    #[serde(deserialize_with = "required")]
    pub burn_rate_tokens_per_hour: Option<Number>,
    /// Ledger cost over that SAME range, so `rate x range hours` reproduces `totalCostUsd` and the
    /// two lines describe one window.
    #[serde(deserialize_with = "required")]
    pub burn_rate_usd_per_hour: Option<Number>,
}

/// One bucket of the turn-derived token trend (source: conversation_turn_usage).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenSeriesPoint {
    /// Local-boundary-aligned bucket start, epoch ms.
    pub bucket_start_ms: Number,
    pub input_tokens: Number,
    pub output_tokens: Number,
    pub cache_creation_tokens: Number,
    pub cache_read_tokens: Number,
    /// Session cost allocated to this bucket proportionally by token share (approximate).
    pub allocated_cost_usd: Number,
    pub turn_count: Number,
}

/// Per-model slice of one cost-series bucket (for the stacked daily bars).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CostSeriesModelSlice {
    #[serde(deserialize_with = "required")]
    pub model_id: Option<String>,
    pub cost_usd: Number,
    pub input_tokens: Number,
    pub output_tokens: Number,
}

/// One local-day (or local-week for 'all') bucket of the session-derived cost trend (source:
/// usage_history, bucketed by session_started_at).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CostSeriesPoint {
    pub bucket_start_ms: Number,
    pub cost_usd: Number,
    pub input_tokens: Number,
    pub output_tokens: Number,
    pub session_count: Number,
    /// Per-model splits of this bucket (sums equal the bucket totals).
    pub by_model: Vec<CostSeriesModelSlice>,
}

/// Per-model rollup over the selected range (source: usage_history).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelUsageBreakdown {
    /// Normalized model id; null when the agent reported none.
    #[serde(deserialize_with = "required")]
    pub model_id: Option<String>,
    #[serde(deserialize_with = "required")]
    pub model_display_name: Option<String>,
    pub input_tokens: Number,
    pub output_tokens: Number,
    pub cost_usd: Number,
    pub session_count: Number,
}

/// Per-agent rollup over the selected range (source: usage_history.agent).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentUsageBreakdown {
    /// Agent name as recorded on the session; null for rows predating the agent column.
    #[serde(deserialize_with = "required")]
    pub agent: Option<String>,
    pub input_tokens: Number,
    pub output_tokens: Number,
    pub cost_usd: Number,
    pub session_count: Number,
}

/// Per-effort rollup over the selected range (source: usage_history.effort, the session's
/// last-applied `--effort` value).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EffortUsageBreakdown {
    /// Applied effort level; null means agent default (no flag) - a real bucket, rendered as
    /// "(default)", not missing data.
    #[serde(deserialize_with = "required")]
    pub effort: Option<String>,
    pub input_tokens: Number,
    pub output_tokens: Number,
    pub cost_usd: Number,
    pub session_count: Number,
}

/// Per-project sub-totals for the app-wide rollup's comparison table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectUsageSummary {
    pub project_id: String,
    pub project_name: String,
    pub input_tokens: Number,
    pub output_tokens: Number,
    /// Main-thread cache read from the turn ledger, for the Tokens view's table.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_read_tokens: Option<Number>,
    pub cost_usd: Number,
    pub session_count: Number,
    pub tool_call_count: Number,
    pub lines_added: Number,
    pub lines_removed: Number,
    pub files_changed: Number,
    pub total_duration_ms: Number,
    /// Active (agent-working) ms in range, and the sessions the interval ledger covers.
    pub active_ms: Number,
    /// Waiting (idle, approvals included) ms over the same covered sessions.
    pub waiting_ms: Number,
    pub active_sessions_covered: Number,
    /// Most recent session start in range (epoch ms); null when no sessions.
    #[serde(deserialize_with = "required")]
    pub last_active_ms: Option<Number>,
    /// Dominant agent by tokens in range; null when none recorded.
    #[serde(deserialize_with = "required")]
    pub top_agent: Option<String>,
}

/// One in-flight (running/queued) session, snapshotted from the live `SessionManager` for the
/// usage-dashboard's server-side live overlay.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveSessionRow {
    pub session_record_id: String,
    pub project_id: String,
    /// ISO session start time.
    pub started_at_iso: String,
    pub input_tokens: Number,
    pub output_tokens: Number,
    pub cost_usd: Number,
    #[serde(deserialize_with = "required")]
    pub total_duration_ms: Option<Number>,
    pub tool_call_count: Number,
    #[serde(deserialize_with = "required")]
    pub model_id: Option<String>,
    #[serde(deserialize_with = "required")]
    pub model_display_name: Option<String>,
    #[serde(deserialize_with = "required")]
    pub agent: Option<String>,
    #[serde(deserialize_with = "required")]
    pub effort: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageDashboardStatsLiveLedgerBaseline {
    pub cost_usd: Number,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageDashboardStatsSkippedProject {
    pub project_id: String,
    pub project_name: String,
}

/// Composite payload for the usage dashboard and the `kangentic_get_usage_stats` MCP tool.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageDashboardStats {
    pub scope: UsageStatsScope,
    pub period: OrUnknown<UsageTimePeriod>,
    /// Inclusive x-domain start of the token series.
    pub range_start_ms: Number,
    /// Exclusive x-domain end ("now" for open-ended periods).
    pub range_end_ms: Number,
    /// Uniform token-series bucket width.
    pub bucket_size_ms: Number,
    /// Uniform cost-series bucket width (local day, or local week for 'all').
    pub cost_bucket_size_ms: Number,
    pub generated_at_ms: Number,
    pub kpis: UsageKpis,
    /// KPI totals of the immediately-preceding window (yesterday / last week / last month / prior
    /// 2h; the prior day for a drill), powering the hero tiles' "vs previous period" deltas.
    #[serde(deserialize_with = "required")]
    pub previous_kpis: Option<UsageKpis>,
    pub token_series: Vec<TokenSeriesPoint>,
    pub cost_series: Vec<CostSeriesPoint>,
    /// Main-thread fresh input and output per token-series bucket (`bucketSizeMs`), split by base
    /// model, from the per-turn ledger: the Tokens view's by-model bars, which sum to the Tokens
    /// tile.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token_model_series: Option<Vec<CostSeriesPoint>>,
    pub by_model: Vec<ModelUsageBreakdown>,
    pub by_agent: Vec<AgentUsageBreakdown>,
    pub by_effort: Vec<EffortUsageBreakdown>,
    /// Per-subagent-type rollup over the selected range (source: conversation_turn_usage rows with
    /// a non-null subagent_id), heaviest first.
    pub by_subagent_type: Vec<SubagentUsageTotals>,
    /// Agents that ran in this range and CANNOT report subagent usage, so their fan-outs are absent
    /// from `bySubagentType` rather than absent from reality.
    pub subagent_blind_agents: Vec<String>,
    /// What this window's ledger ALREADY holds for the sessions the renderer is about to layer its
    /// in-memory live overlay on top of.
    pub live_ledger_baseline: UsageDashboardStatsLiveLedgerBaseline,
    /// Oldest timestamp in the per-turn ledger across the scoped projects, or null when no project
    /// has turn rows.
    #[serde(deserialize_with = "required")]
    pub earliest_turn_ms: Option<Number>,
    /// Headless calls Kangentic made on the user's behalf in the range (Condition checks, workflow
    /// step checks, task summaries, task titles, terminal names), from `background_calls`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<BackgroundUsage>,
    /// What the tasks' Design agents spent in the range (#1453).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub design_agents: Option<DesignAgentUsage>,
    /// Present only for scope.kind === 'all'.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub per_project: Option<Vec<ProjectUsageSummary>>,
    /// Projects whose DB could not be read and were skipped (app-wide scope).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped_projects: Option<Vec<UsageDashboardStatsSkippedProject>>,
    /// The retrieval worker, which runs every usage read, could not answer, so the read stopped at
    /// the first project that hit it and every figure here is incomplete.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index_restarting: Option<bool>,
}

/// The sums the Design agents card shows.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignAgentUsageTotals {
    pub cost_usd: Number,
    pub tool_call_count: Number,
    /// From the turn ledger, main thread only, as the Tokens tile counts them.
    pub input_tokens: Number,
    pub output_tokens: Number,
    /// Design agent sessions in the range; a resumed conversation is one per session.
    pub session_count: Number,
}

/// Design agent sessions on one agent, base model and effort (a lane segment and legend entry).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignAgentModelEffortUsage {
    #[serde(deserialize_with = "required")]
    pub agent: Option<String>,
    /// The base model id (a context-window suffix dropped), or null when none was reported.
    #[serde(deserialize_with = "required")]
    pub model_id: Option<String>,
    #[serde(deserialize_with = "required")]
    pub model_display_name: Option<String>,
    /// Null is the CLI's own level.
    #[serde(deserialize_with = "required")]
    pub effort: Option<String>,
    pub cost_usd: Number,
    pub tool_call_count: Number,
    /// From the turn ledger, main thread only, as the Tokens tile counts them.
    pub input_tokens: Number,
    pub output_tokens: Number,
    /// Design agent sessions in the range; a resumed conversation is one per session.
    pub session_count: Number,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignAgentUsage {
    pub totals: DesignAgentUsageTotals,
    /// Most cost first.
    pub by_model_effort: Vec<DesignAgentModelEffortUsage>,
}

/// One agent and model a set of background calls ran on, with how many.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundModelCount {
    pub agent: String,
    /// The model the CLI reported, else the one asked for, else null (the agent's default).
    #[serde(deserialize_with = "required")]
    pub model_id: Option<String>,
    pub calls: Number,
}

/// The sums the Background card and its history rows show.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundCallTotals {
    pub calls: Number,
    /// Calls whose CLI run did not succeed (failed or timed out); still paid for.
    pub failed_calls: Number,
    /// Calls whose agent reported usage; the token sums cover only these.
    pub reported_calls: Number,
    pub input_tokens: Number,
    pub cache_creation_input_tokens: Number,
    pub cache_read_input_tokens: Number,
    pub output_tokens: Number,
    /// Summed cost, or null when no call in the set reported one.
    #[serde(deserialize_with = "required")]
    pub cost_usd: Option<Number>,
    pub duration_ms: Number,
}

/// One job's calls across the range (a Background card band and legend entry).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundJobUsage {
    pub job: OrUnknown<BackgroundCallJob>,
    pub calls: Number,
    /// Calls whose CLI run did not succeed (failed or timed out); still paid for.
    pub failed_calls: Number,
    /// Calls whose agent reported usage; the token sums cover only these.
    pub reported_calls: Number,
    pub input_tokens: Number,
    pub cache_creation_input_tokens: Number,
    pub cache_read_input_tokens: Number,
    pub output_tokens: Number,
    /// Summed cost, or null when no call in the set reported one.
    #[serde(deserialize_with = "required")]
    pub cost_usd: Option<Number>,
    pub duration_ms: Number,
    /// Most calls first.
    pub models: Vec<BackgroundModelCount>,
}

/// One job's calls on one local day (a history row).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundDayUsage {
    /// Local midnight of the day (epoch ms).
    pub day_start_ms: Number,
    pub job: OrUnknown<BackgroundCallJob>,
    pub calls: Number,
    /// Calls whose CLI run did not succeed (failed or timed out); still paid for.
    pub failed_calls: Number,
    /// Calls whose agent reported usage; the token sums cover only these.
    pub reported_calls: Number,
    pub input_tokens: Number,
    pub cache_creation_input_tokens: Number,
    pub cache_read_input_tokens: Number,
    pub output_tokens: Number,
    /// Summed cost, or null when no call in the set reported one.
    #[serde(deserialize_with = "required")]
    pub cost_usd: Option<Number>,
    pub duration_ms: Number,
    /// Most calls first.
    pub models: Vec<BackgroundModelCount>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundUsage {
    pub totals: BackgroundCallTotals,
    /// Every job, in `BACKGROUND_CALL_JOBS` order, a job with no calls at zero.
    pub by_job: Vec<BackgroundJobUsage>,
    /// Days with calls, newest first, jobs in `BACKGROUND_CALL_JOBS` order within a day.
    pub by_day: Vec<BackgroundDayUsage>,
}

/// Two reports whose `resets_at` differ by at most this many seconds describe the same window.
pub const RATE_LIMIT_RESET_EPSILON_SECONDS: Number = Number::new(60.0);

impl RateLimitWindow {
    /// The window's reset generation. A report with no stamp is generation 0.
    #[must_use]
    pub fn generation_or_zero(&self) -> Number {
        self.generation.unwrap_or(Number::ZERO)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn reads_a_missing_generation_as_zero() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "rate-limit-generation") {
            case.assert_returns(&case.argument::<RateLimitWindow>(0).generation_or_zero());
        }
    }
}
