//! The requests of `RetrievalMethods` that no other crate names. What the app asks most is in
//! `kangentic_retrieval_index`.

use indexmap::IndexMap;
use kangentic_activity_tracking::ToolBreakdownReplayResult;
use kangentic_agent_core::transcripts::{ReadFacts, SessionFacts};
use kangentic_agent_launch::conversation::TranscriptAnchor;
use kangentic_retrieval_index::remote_targets::RemoteTargets;
use kangentic_retrieval_index::search::task_knowledge::{TaskKnowledge, TaskKnowledgeLimits};
use kangentic_retrieval_index::store::ProjectIndexSummary;
use kangentic_retrieval_index::worker::calls::RetrievalRequest;
use kangentic_shared_types::{
    Number, StoredCliTarget, TranscriptLocateRequest, TranscriptPageRequest,
    TranscriptTimelineRequest, TranscriptTimelineResponse, TranscriptToolCounts, TranscriptUsage,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::conversation::indexer::OffTaskRun;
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
    Rollup(
        Option<String>,
        Option<String>,
        Option<Number>,
        Option<Number>,
    ),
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
    DesignAgentGroups(
        Option<String>,
        Option<String>,
        Option<Number>,
        Option<Number>,
    ),
}

/// The answer is what the read of that name gives (`kangentic_usage_stats`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadUsage {
    pub project_id: String,
    #[serde(flatten)]
    pub read: UsageRead,
}
request!(ReadUsage, "usage.read" => Value);

impl UsageRead {
    /// The name of a read that is none of these.
    pub(super) fn unknown_name(params: &Value) -> Option<&str> {
        let name = params["read"].as_str()?;
        // Without its values a known one fails too, but for another reason.
        let read = Self::deserialize(&serde_json::json!({ "read": name }));
        let is_unknown = read.is_err_and(|error| error.to_string().starts_with("unknown variant"));
        is_unknown.then_some(name)
    }
}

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

/// An agent that ran for no task: a design agent, or one of a workflow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordOffTaskAgentTurns {
    pub project_id: String,
    #[serde(flatten)]
    pub run: OffTaskRun,
    pub remote_targets: RemoteTargets,
}
request!(RecordOffTaskAgentTurns, "index.offTaskAgentTurns" => Value);

/// `MessageTrailReadFacts`: which conversation, and where it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrailFacts {
    pub session_type: String,
    pub agent_session_id: String,
    pub cwd: String,
    #[serde(default)]
    pub cli_target: Option<StoredCliTarget>,
    #[serde(default)]
    pub transcript_path: Option<String>,
}

impl From<TrailFacts> for ReadFacts {
    fn from(facts: TrailFacts) -> Self {
        Self {
            session_type: facts.session_type,
            agent_session_id: facts.agent_session_id,
            cwd: facts.cwd,
            cli_target: facts.cli_target,
            transcript_path: facts.transcript_path,
        }
    }
}

/// [`TranscriptAnchor`] in a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Anchor {
    pub agent_session_id: String,
    pub byte_offset: u64,
    #[serde(default)]
    pub opens_conversation: bool,
}

impl From<Anchor> for TranscriptAnchor {
    fn from(anchor: Anchor) -> Self {
        Self {
            agent_session_id: anchor.agent_session_id,
            byte_offset: anchor.byte_offset,
            opens_conversation: anchor.opens_conversation,
        }
    }
}

/// One run of an agent, by what the app kept of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunTranscriptRef {
    pub agent_name: String,
    pub transcript_path: Option<String>,
    pub agent_session_id: Option<String>,
    pub cwd: Option<String>,
    #[serde(default)]
    pub cli_target: Option<StoredCliTarget>,
}

/// A task's whole conversation, for the viewer. The answer is JSON as text (`TranscriptGetResponse`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadTaskTranscript {
    pub project_id: String,
    /// Any session of the task.
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    /// What the viewer has. It gets only what changed since, when that is less.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known_revision: Option<u64>,
    pub remote_targets: RemoteTargets,
}
request!(ReadTaskTranscript, "transcript.task" => String);

/// A page of a long conversation. The answer is JSON as text (`TranscriptPageResponse`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadPage {
    pub project_id: String,
    pub request: TranscriptPageRequest,
    pub remote_targets: RemoteTargets,
}
request!(ReadPage, "transcript.page" => String);

/// The page with one turn. The answer is JSON as text (`TranscriptLocateResponse`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocateTurn {
    pub project_id: String,
    pub request: TranscriptLocateRequest,
    pub remote_targets: RemoteTargets,
}
request!(LocateTurn, "transcript.locate" => String);

/// The times along a long conversation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadTimeline {
    pub project_id: String,
    pub request: TranscriptTimelineRequest,
    pub remote_targets: RemoteTargets,
}
request!(ReadTimeline, "transcript.timeline" => TranscriptTimelineResponse);

/// The part of a session's conversation a phone shows (`TranscriptWindowSlice`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadWindow {
    pub project_id: String,
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    /// Where a Command Terminal's conversation is now. No record of a session leads to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_terminal: Option<SessionFacts>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_index: Option<Number>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<Number>,
    pub remote_targets: RemoteTargets,
}
request!(ReadWindow, "transcript.window" => Value);

/// What a phone that follows a conversation asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MobileSyncMode {
    /// It reads the conversation itself. Only what comes after is sent.
    Seed,
    /// What changed since.
    Diff,
}

/// What a phone that follows a conversation has to be sent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobileSync {
    /// Names the phone's subscription.
    pub sync_id: String,
    pub project_id: String,
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    /// Where a Command Terminal's conversation is now. No record of a session leads to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_terminal: Option<SessionFacts>,
    pub mode: MobileSyncMode,
    pub remote_targets: RemoteTargets,
}
request!(MobileSync, "transcript.mobileSync" => MobileSynced);

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MobileSynced {
    /// The messages for the phone (`TranscriptEventPayload`).
    pub payloads: Vec<Value>,
    /// The agent's last message as one line.
    pub preview: Option<String>,
}

/// The phone does not follow the conversation any more.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobileRelease {
    pub sync_id: String,
}
request!(MobileRelease, "transcript.mobileRelease" => ());

/// The newest messages of a running session (`TrailRead`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadTrail {
    pub facts: TrailFacts,
    /// Where the last read ended.
    pub cursor: Option<u64>,
    pub remote_targets: RemoteTargets,
}
request!(ReadTrail, "transcript.trailRead" => Value);

/// The last thing an agent said in its turn (`AgentReply`), or null.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadFinalReply {
    pub facts: TrailFacts,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<Anchor>,
    pub remote_targets: RemoteTargets,
}
request!(ReadFinalReply, "transcript.finalReply" => Value);

/// What was typed in a turn (`TurnUserMessages`), or null when nobody can tell.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadTurnUserMessages {
    pub facts: TrailFacts,
    pub since: Option<Anchor>,
    pub remote_targets: RemoteTargets,
}
request!(ReadTurnUserMessages, "transcript.turnUserMessages" => Value);

/// What the owner answered after a mark (`OwnerReply`), or null when nobody can tell.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadOwnerReplies {
    pub facts: TrailFacts,
    pub marker: String,
    pub remote_targets: RemoteTargets,
}
request!(ReadOwnerReplies, "transcript.ownerReplies" => Value);

/// What was typed in the newest turn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadLatestTurnMessages {
    pub facts: TrailFacts,
    pub remote_targets: RemoteTargets,
}
request!(ReadLatestTurnMessages, "transcript.latestTurnMessages" => Option<Vec<String>>);

/// The end of a conversation that is gone, as text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadRecapTail {
    pub project_id: String,
    pub agent_session_id: String,
    pub max_chars: usize,
}
request!(ReadRecapTail, "transcript.recapTail" => Option<String>);

/// The tokens of a run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadTranscriptUsage {
    #[serde(flatten)]
    pub run: RunTranscriptRef,
}
request!(ReadTranscriptUsage, "transcript.usage" => Option<TranscriptUsage>);

/// The tool calls of a run, between two times.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadToolCounts {
    #[serde(flatten)]
    pub run: RunTranscriptRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since_ms: Option<Number>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until_ms: Option<Number>,
}
request!(ReadToolCounts, "transcript.toolCounts" => Option<TranscriptToolCounts>);

/// How many tokens each tool's results took, between two times.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadToolResultTokens {
    #[serde(flatten)]
    pub run: RunTranscriptRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since_ms: Option<Number>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until_ms: Option<Number>,
}
request!(ReadToolResultTokens, "transcript.toolResultTokens" => Option<IndexMap<String, Number>>);

/// Whether the result of a tool call is in the conversation already.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadToolResultsWritten {
    #[serde(flatten)]
    pub run: RunTranscriptRef,
    pub tool_use_id: String,
}
request!(ReadToolResultsWritten, "transcript.toolResultsWritten" => Option<bool>);
