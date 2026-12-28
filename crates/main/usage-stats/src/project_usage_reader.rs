//! What the usage page reads from one project's database.

use std::error::Error;
use std::future::Future;

use kangentic_shared_types::{Number, SubagentUsageTotals};
use serde::{Deserialize, Serialize};

use kangentic_activity_tracking::ActivityTotals;

/// A span of time, from `since` on and before `until`. Each end is given both ways, because one table keeps
/// ISO text and another keeps milliseconds. A missing end is open.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageWindow {
    pub since_iso: Option<String>,
    pub until_iso: Option<String>,
    pub since_ms: Option<Number>,
    pub until_ms: Option<Number>,
}

/// The sums of `usage_history` over a window.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageWindowTotals {
    pub session_count: Number,
    pub total_cost_usd: Number,
    pub total_input_tokens: Number,
    pub total_output_tokens: Number,
    pub tool_call_count: Number,
    pub lines_added: Number,
    pub lines_removed: Number,
    pub files_changed: Number,
    pub compaction_count: Number,
    pub total_duration_ms: Number,
    /// The sessions whose agent reported a cost.
    pub cost_known_count: Number,
    pub min_session_started_at: Option<String>,
    pub max_session_started_at: Option<String>,
}

/// A window's sessions of one model, agent and effort.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageRollupRow {
    pub model_id: Option<String>,
    pub model_display_name: Option<String>,
    pub agent: Option<String>,
    pub effort: Option<String>,
    pub input_tokens: Number,
    pub output_tokens: Number,
    pub cost_usd: Number,
    pub session_count: Number,
}

/// The sessions of one model that began in one group of time.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageCostGroupRow {
    /// A multiple of the group's length, counted in UTC.
    pub bucket_start_ms: Number,
    pub model_id: Option<String>,
    pub cost_usd: Number,
    pub input_tokens: Number,
    pub output_tokens: Number,
    pub session_count: Number,
}

/// The turns of one model in one group of time.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupedTurnUsageRow {
    /// A multiple of the group's length, counted in UTC.
    pub bucket_start_ms: Number,
    pub model_id: Option<String>,
    pub input_tokens: Number,
    pub output_tokens: Number,
    pub cache_creation_tokens: Number,
    pub cache_read_tokens: Number,
    pub turn_count: Number,
    /// The turns' share of what their sessions cost, by tokens.
    pub allocated_cost_usd: Number,
}

/// The headless calls of one job, agent and model in one group of time.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundCallGroupRow {
    pub bucket_start_ms: Number,
    pub job: String,
    pub agent: String,
    pub model_id: Option<String>,
    pub calls: Number,
    pub failed_calls: Number,
    /// The calls whose agent reported usage. The tokens are of these.
    pub reported_calls: Number,
    pub input_tokens: Number,
    pub cache_creation_input_tokens: Number,
    pub cache_read_input_tokens: Number,
    pub output_tokens: Number,
    /// `None` when no call reported a cost.
    pub cost_usd: Option<Number>,
    pub duration_ms: Number,
}

/// A window's Design agent sessions of one agent, model and effort.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignAgentGroupRow {
    pub model_id: Option<String>,
    pub model_display_name: Option<String>,
    pub agent: Option<String>,
    pub effort: Option<String>,
    pub input_tokens: Number,
    pub output_tokens: Number,
    pub cost_usd: Number,
    pub session_count: Number,
    pub tool_call_count: Number,
}

/// What the ledger already holds for some running sessions.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepresentedSums {
    pub cost_usd: Number,
    pub input_tokens: Number,
    pub output_tokens: Number,
}

/// Why a read has no answer.
#[derive(Debug, thiserror::Error)]
pub enum UsageReadError {
    /// The process that runs the reads does not answer, so no other project's read would either.
    #[error("{0}")]
    WorkerUnavailable(String),
    #[error(transparent)]
    Failed(#[from] Box<dyn Error + Send + Sync>),
}

type Read<Answer> = Result<Answer, UsageReadError>;

/// The reads of one project. Over a long history they take seconds, so the app has them answered by its
/// index process, and the reader there works on that process's own connection.
///
/// The activity totals of a reader with a connection are `ActivityIntervalStore::activity_totals`.
pub trait UsageReader {
    fn usage_totals(&self, window: &UsageWindow) -> impl Future<Output = Read<UsageWindowTotals>>;

    fn usage_rollup(&self, window: &UsageWindow)
    -> impl Future<Output = Read<Vec<UsageRollupRow>>>;

    fn usage_cost_groups(
        &self,
        window: &UsageWindow,
        group_ms: f64,
    ) -> impl Future<Output = Read<Vec<UsageCostGroupRow>>>;

    fn turn_groups(
        &self,
        window: &UsageWindow,
        group_ms: f64,
    ) -> impl Future<Output = Read<Vec<GroupedTurnUsageRow>>>;

    /// How many of the sessions the ledger already counts in the window.
    fn count_sessions_represented(
        &self,
        window: &UsageWindow,
        session_record_ids: &[String],
    ) -> impl Future<Output = Read<Number>>;

    /// What the ledger already holds for the sessions in the window.
    fn sum_sessions_represented(
        &self,
        window: &UsageWindow,
        session_record_ids: &[String],
    ) -> impl Future<Output = Read<RepresentedSums>>;

    fn subagent_totals(
        &self,
        window: &UsageWindow,
    ) -> impl Future<Output = Read<Vec<SubagentUsageTotals>>>;

    /// The time of the oldest turn there is, in any window.
    fn earliest_turn_ms(&self) -> impl Future<Output = Read<Option<Number>>>;

    fn activity_totals(&self, window: &UsageWindow) -> impl Future<Output = Read<ActivityTotals>>;

    fn background_call_groups(
        &self,
        window: &UsageWindow,
        group_ms: f64,
    ) -> impl Future<Output = Read<Vec<BackgroundCallGroupRow>>>;

    fn design_agent_groups(
        &self,
        window: &UsageWindow,
    ) -> impl Future<Output = Read<Vec<DesignAgentGroupRow>>>;
}
