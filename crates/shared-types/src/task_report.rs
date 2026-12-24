//! The report on a completed task.

use serde::{Deserialize, Serialize};

use crate::json::required;
use crate::text_enum::string_enum;
use crate::{
    AutomationType, BackgroundCallJob, Number, OrUnknown, PerToolStat, SessionSummary, SwimlaneRole,
};

/// A board column as the completed task view draws it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskReportColumn {
    pub swimlane_id: String,
    pub name: String,
    pub color: String,
    /// The column's persisted lucide icon name, or null for its role default.
    #[serde(deserialize_with = "required")]
    pub icon: Option<String>,
    #[serde(deserialize_with = "required")]
    pub role: Option<OrUnknown<SwimlaneRole>>,
}

/// The agent time inside a stretch of the task: how long the agent worked (Active) and how long it
/// waited on you (Waiting, approvals included).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskReportActivitySplit {
    #[serde(deserialize_with = "required")]
    pub active_ms: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub waiting_ms: Option<Number>,
}

/// One stay in a column, from `task_moves`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskReportVisit {
    #[serde(deserialize_with = "required")]
    pub active_ms: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub waiting_ms: Option<Number>,
    pub started_at: String,
    pub duration_ms: Number,
}

/// A column on the task's route: its total time and each visit, first first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskReportRouteColumn {
    pub swimlane_id: String,
    pub name: String,
    pub color: String,
    /// The column's persisted lucide icon name, or null for its role default.
    #[serde(deserialize_with = "required")]
    pub icon: Option<String>,
    #[serde(deserialize_with = "required")]
    pub role: Option<OrUnknown<SwimlaneRole>>,
    #[serde(deserialize_with = "required")]
    pub active_ms: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub waiting_ms: Option<Number>,
    pub total_ms: Number,
    pub visits: Vec<TaskReportVisit>,
}

string_enum! {
    /// What one activity band of a finished task was: the agent working, the agent waiting on you
    /// after a turn, or waiting on an approval or a question.
    pub enum TaskReportActivityKind {
        Active = "active",
        Waiting = "waiting",
        Approval = "approval",
    }
}

/// One closed activity interval, clipped to the task's span and cut at each column move.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskReportActivityBand {
    pub started_at: String,
    pub duration_ms: Number,
    pub kind: TaskReportActivityKind,
    /// The column the task sat in during the band; null when no move says.
    #[serde(deserialize_with = "required")]
    pub swimlane_id: Option<String>,
}

/// How a task's agent time split, from `session_activity_intervals` (closed intervals only).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskReportActivity {
    pub active_ms: Number,
    /// Every wait on you, `approvalMs` included.
    pub waiting_ms: Number,
    pub approval_ms: Number,
    /// Oldest first, for the Route card's timeline.
    pub bands: Vec<TaskReportActivityBand>,
}

/// Which part of a task's conversation an open asks for: a Route column's tab (and, from a
/// repeat-stay row, one stay in it), or null for All.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationTabRequest {
    #[serde(deserialize_with = "required")]
    pub swimlane_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visit_started_at: Option<String>,
}

/// One session record: one run of an agent process.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskReportRun {
    #[serde(deserialize_with = "required")]
    pub active_ms: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub waiting_ms: Option<Number>,
    pub record_id: String,
    /// The agent that ran it (`sessions.session_type`), for reading its permission mode's label.
    pub agent: String,
    pub started_at: String,
    /// How the run's process exited: null for a run that was suspended or is still going.
    #[serde(deserialize_with = "required")]
    pub exit_code: Option<Number>,
    /// The base model's label (a context-window note stripped), or null when none was reported.
    #[serde(deserialize_with = "required")]
    pub model: Option<String>,
    /// The `--effort` applied to the run, or null for the agent's default.
    #[serde(deserialize_with = "required")]
    pub effort: Option<String>,
    #[serde(deserialize_with = "required")]
    pub permission_mode: Option<String>,
    /// This run's own share of its conversation's cost and runtime (`legDeltas`).
    #[serde(deserialize_with = "required")]
    pub cost_usd: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub runtime_ms: Option<Number>,
    pub tool_call_count: Number,
    pub compaction_count: Number,
    pub tool_breakdown: Vec<PerToolStat>,
    /// The isolated column it ran in, else the route columns it overlapped; empty when unknown.
    pub columns: Vec<TaskReportColumn>,
}

/// The runs of one conversation (`COALESCE(agent_session_id, id)`), oldest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskReportConversation {
    /// The agent's session id when it has one, else the first record's id.
    pub conversation_id: String,
    /// The isolated column whose own conversation this is; null for the task's main one.
    #[serde(deserialize_with = "required")]
    pub isolated_column: Option<TaskReportColumn>,
    pub runs: Vec<TaskReportRun>,
}

string_enum! {
    /// Which agent spent it: the task's main conversation, its isolated columns' own conversations,
    /// or its Design agent (#1453).
    pub enum TaskReportAgentKind {
        Main = "main",
        Isolated = "isolated",
        Design = "design",
    }
}

string_enum! {
    /// Where the Agents card's tokens came from: the turn ledger (subagents included), where Input
    /// is fresh input and cache writes and Cache read is apart from it, or each conversation's
    /// latest session row when the ledger cannot be read, where Input includes the cache and there
    /// is no Cache read.
    pub enum TaskReportAgentTokenSource {
        Ledger = "ledger",
        Sessions = "sessions",
    }
}

/// One row of the Agents card: what one kind of agent spent on the task.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskReportAgentUsage {
    pub kind: TaskReportAgentKind,
    /// The base model labels its runs reported, joined with ", "; null when none did.
    #[serde(deserialize_with = "required")]
    pub model: Option<String>,
    /// The efforts its runs applied, joined with ", "; null for the agent's default.
    #[serde(deserialize_with = "required")]
    pub effort: Option<String>,
    pub conversation_count: Number,
    /// Null, never zero, when nothing was read: always for the Design agent, whose turns are not
    /// the task's.
    #[serde(deserialize_with = "required")]
    pub input_tokens: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub output_tokens: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub cache_read_tokens: Option<Number>,
    pub tool_call_count: Number,
    /// Null, never zero, when no run reported a cost.
    #[serde(deserialize_with = "required")]
    pub cost_usd: Option<Number>,
}

string_enum! {
    /// What happened to an automation a Condition check was asked about: it ran, it was skipped
    /// (the Condition was not met, or a later gate stopped it), or something broke (the automation
    /// failed, or the check never answered).
    pub enum TaskReportCallOutcome {
        Ran = "ran",
        Skipped = "skipped",
        Error = "error",
    }
}

/// A background call the task paid for: one row per automation a Condition check answered, met or
/// not, plus each call of another job, such as a title.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskReportBackgroundCall {
    /// The `background_calls` row, or null when the run's call is not on record.
    #[serde(deserialize_with = "required")]
    pub call_id: Option<String>,
    pub job: OrUnknown<BackgroundCallJob>,
    #[serde(deserialize_with = "required")]
    pub column: Option<TaskReportColumn>,
    /// The automation the check answered, with its type; null for a call with no automation.
    #[serde(deserialize_with = "required")]
    pub automation_name: Option<String>,
    #[serde(deserialize_with = "required")]
    pub automation_type: Option<OrUnknown<AutomationType>>,
    /// The automation's Condition text, for the row's title.
    #[serde(deserialize_with = "required")]
    pub condition: Option<String>,
    /// What happened to the automation; null for a call with no automation (a title).
    #[serde(deserialize_with = "required")]
    pub outcome: Option<TaskReportCallOutcome>,
    /// Why: the Automation agent's reason for its answer, the skip reason, or the error.
    #[serde(deserialize_with = "required")]
    pub reason: Option<String>,
    pub started_at: String,
    #[serde(deserialize_with = "required")]
    pub model: Option<String>,
    #[serde(deserialize_with = "required")]
    pub effort: Option<String>,
    #[serde(deserialize_with = "required")]
    pub duration_ms: Option<Number>,
    /// Null, never zero, when the agent reported none.
    #[serde(deserialize_with = "required")]
    pub cost_usd: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub tokens: Option<Number>,
}

/// The Runs table's Total row, over every run of every conversation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskReportRunsTotal {
    pub run_count: Number,
    /// Null, never zero, when no run reported one; a run that did not leaves the rest.
    #[serde(deserialize_with = "required")]
    pub runtime_ms: Option<Number>,
    /// The task's whole split (`TaskReport.activity`), never a sum of the runs, so the Total
    /// matches the header strip.
    #[serde(deserialize_with = "required")]
    pub active_ms: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub waiting_ms: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub cost_usd: Option<Number>,
    pub tool_call_count: Number,
    pub compaction_count: Number,
}

/// The Agents card's Total row: its rows added up.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskReportAgentsTotal {
    #[serde(deserialize_with = "required")]
    pub input_tokens: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub output_tokens: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub cache_read_tokens: Option<Number>,
    pub tool_call_count: Number,
    #[serde(deserialize_with = "required")]
    pub cost_usd: Option<Number>,
}

/// The Background calls card's Total.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskReportBackgroundCallsTotal {
    #[serde(deserialize_with = "required")]
    pub duration_ms: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub cost_usd: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub tokens: Option<Number>,
}

/// The Total rows of the Usage tab's cards.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskReportTotals {
    pub runs: TaskReportRunsTotal,
    pub agents: TaskReportAgentsTotal,
    pub background_calls: TaskReportBackgroundCallsTotal,
}

/// Whether a task summary is written, and why not when it is not.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum TaskReportSummaryState {
    Written { text: String },
    Pending,
    Off,
    IndexingOff,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskReportKnowledgeCommit {
    pub sha: String,
    pub subject: String,
    pub committed_at: String,
}

/// What the Knowledge Graph links to the task: its commits and the files its sessions changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskReportKnowledge {
    pub commits: Vec<TaskReportKnowledgeCommit>,
    pub commit_count: Number,
    pub changed_files: Vec<String>,
    pub changed_file_count: Number,
}

/// The agent's last message in the task's newest conversation (`sessions.getTaskLastMessage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskLastMessage {
    pub text: String,
    /// When it was written, UTC ISO 8601; null when the transcript did not say.
    #[serde(deserialize_with = "required")]
    pub written_at: Option<String>,
}

/// Everything the completed task view shows, read in one call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskReport {
    #[serde(deserialize_with = "required")]
    pub summary: Option<SessionSummary>,
    /// The earlier of the first move into a working column and the first session start.
    #[serde(deserialize_with = "required")]
    pub started_at: Option<String>,
    /// The last move into Done, else the last session end.
    #[serde(deserialize_with = "required")]
    pub ended_at: Option<String>,
    pub route: Vec<TaskReportRouteColumn>,
    /// Null when the task has no closed activity interval (the ledger starts 2026-07-23).
    #[serde(deserialize_with = "required")]
    pub activity: Option<TaskReportActivity>,
    pub conversations: Vec<TaskReportConversation>,
    /// Main, Isolated and Design, in that order, each only when it ran.
    pub agents: Vec<TaskReportAgentUsage>,
    /// `sessions` when the turn ledger cannot be read (indexing off, or the index restarting).
    pub agent_token_source: TaskReportAgentTokenSource,
    pub background_calls: Vec<TaskReportBackgroundCall>,
    pub totals: TaskReportTotals,
    /// Null when the index cannot be read.
    #[serde(deserialize_with = "required")]
    pub knowledge: Option<TaskReportKnowledge>,
    pub summary_state: TaskReportSummaryState,
}
