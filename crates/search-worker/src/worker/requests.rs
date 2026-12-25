//! The requests of `RetrievalMethods` that no other crate names. What the app asks most is in
//! `kangentic_search_index`.

use indexmap::IndexMap;
use kangentic_activity_tracking::ToolBreakdownReplayResult;
use kangentic_search_index::calls::RetrievalRequest;
use kangentic_search_index::store::ProjectIndexSummary;
use kangentic_search_index::task_knowledge::{TaskKnowledge, TaskKnowledgeLimits};
use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::conversation::usage::TaskConversationUsageRow;

/// Makes a struct a request.
macro_rules! request {
    ($request:ty, $method:literal => $answer:ty) => {
        impl RetrievalRequest for $request {
            const METHOD: &'static str = $method;
            type Answer = $answer;
        }
    };
}

/// One read of the usage page, with the values of `ProjectUsageReader` in their order. A time is an ISO text, or
/// milliseconds since 1970.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "read", content = "args")]
pub enum UsageRead {
    /// Since, until.
    #[serde(rename = "getUsageTotals")]
    Totals(Option<String>, Option<String>),
    /// Since, until, and the same in milliseconds.
    #[serde(rename = "listUsageRollup")]
    Rollup(Option<String>, Option<String>, Option<Number>, Option<Number>),
    /// Since, until, and how long a group is.
    #[serde(rename = "listUsageCostGroups")]
    CostGroups(Option<String>, Option<String>, Number),
    /// Since, how long a group is, until, and since and until for the cost of the sessions.
    #[serde(rename = "listTurnGroups")]
    TurnGroups(
        Option<Number>,
        Number,
        Option<Number>,
        Option<String>,
        Option<String>,
    ),
    /// Since, until, and the sessions.
    #[serde(rename = "countSessionsRepresented")]
    CountSessions(Option<String>, Option<String>, Vec<String>),
    /// Since, until, and the sessions.
    #[serde(rename = "sumSessionsRepresented")]
    SumSessions(Option<String>, Option<String>, Vec<String>),
    /// Since, until.
    #[serde(rename = "listSubagentTotals")]
    SubagentTotals(Option<Number>, Option<Number>),
    #[serde(rename = "getEarliestTurnMs")]
    EarliestTurn(),
    /// Since, until.
    #[serde(rename = "getActivityTotals")]
    ActivityTotals(Option<Number>, Option<Number>),
    /// Since, until, and how long a group is.
    #[serde(rename = "listBackgroundCallGroups")]
    BackgroundCallGroups(Option<String>, Option<String>, Number),
    /// Since, until, and the same in milliseconds.
    #[serde(rename = "listDesignAgentGroups")]
    DesignAgentGroups(Option<String>, Option<String>, Option<Number>, Option<Number>),
}

/// The answer is what the read of that name gives (`kangentic_activity_tracking::usage_stats`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadUsage {
    pub project_id: String,
    #[serde(flatten)]
    pub read: UsageRead,
}
request!(ReadUsage, "usage.read" => Value);

/// What each conversation of a task used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskConversations {
    pub project_id: String,
    pub task_id: String,
}
request!(TaskConversations, "usage.taskConversations" => Vec<TaskConversationUsageRow>);

/// Counts the tool calls of finished sessions again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayToolBreakdowns {
    pub sessions_dir: String,
    pub session_ids: Vec<String>,
}
request!(ReplayToolBreakdowns, "sessions.replayToolBreakdowns" => ToolBreakdownReplayResult);

/// [`TaskKnowledgeLimits`] in a request. None has no limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnowledgeLimits {
    pub commits: Option<usize>,
    pub files: Option<usize>,
}

impl From<KnowledgeLimits> for TaskKnowledgeLimits {
    fn from(limits: KnowledgeLimits) -> Self {
        Self {
            commits: limits.commits,
            files: limits.files,
        }
    }
}

/// What the index knows of some tasks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadTaskKnowledge {
    pub project_id: String,
    pub task_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// The tool's own when it is not given.
    pub limits: Option<KnowledgeLimits>,
}
request!(ReadTaskKnowledge, "task.knowledge" => IndexMap<String, TaskKnowledge>);

/// How much is indexed of each project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSummaries {
    pub project_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectIndexSummaryRow {
    pub project_id: String,
    #[serde(flatten)]
    pub summary: ProjectIndexSummary,
}
request!(ProjectSummaries, "projects.summaries" => Vec<Option<ProjectIndexSummaryRow>>);
