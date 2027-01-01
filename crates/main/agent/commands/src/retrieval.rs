//! What the commands ask the search worker, beside what `kangentic-retrieval-index` names: the requests, for the
//! worker to answer.

use indexmap::IndexMap;
use kangentic_retrieval_index::remote_targets::RemoteTargets;
use kangentic_retrieval_index::worker::calls::{
    CallTimeout, RetrievalCalls, RetrievalRequest, call,
};
use kangentic_shared_domain::conversation::TranscriptView;
use kangentic_shared_types::{SessionSummary, SubagentUsageTotals, TaskFanOut};
use serde::{Deserialize, Serialize};

use crate::error::{CommandError, Result};
use crate::response::CommandResponse;

/// The cost and the tokens of every task of a project that has some, by the task's id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummaries {
    pub project_id: String,
}

impl RetrievalRequest for SessionSummaries {
    const METHOD: &'static str = "sessions.summaries";
    type Answer = IndexMap<String, SessionSummary>;
}

/// What the subagents of a task used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskSubagents {
    pub project_id: String,
    pub task_id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskSubagentUsage {
    pub by_subagent_type: Vec<SubagentUsageTotals>,
    pub fan_outs: Vec<TaskFanOut>,
}

impl RetrievalRequest for TaskSubagents {
    const METHOD: &'static str = "usage.taskSubagents";
    type Answer = TaskSubagentUsage;
}

/// The conversation of one session, read and laid out as text. The worker answers it with
/// [`render_structured_transcript`](crate::render_structured_transcript).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StructuredTranscript {
    pub request: StructuredTranscriptRequest,
    pub project_id: Option<String>,
    pub remote_targets: RemoteTargets,
}

impl RetrievalRequest for StructuredTranscript {
    const METHOD: &'static str = "transcript.structured";
    type Answer = CommandResponse;
}

/// `StructuredTranscriptRequest`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StructuredTranscriptRequest {
    pub record: TranscriptRecord,
    pub view: TranscriptView,
    /// Only the last entries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tail: Option<usize>,
    pub char_budget: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub around_uuid: Option<String>,
    /// How many entries around that one.
    pub context_turns: usize,
}

/// The session whose conversation it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptRecord {
    pub id: String,
    pub session_type: String,
    pub agent_session_id: String,
    pub cwd: String,
    #[serde(default)]
    pub cli_target: Option<String>,
    #[serde(default)]
    pub transcript_path: Option<String>,
}

/// Asks the worker, and waits as long as a person would.
pub(crate) async fn ask<Request: RetrievalRequest>(
    calls: &dyn RetrievalCalls,
    request: &Request,
) -> Result<Request::Answer> {
    let answer = call(calls, request, CallTimeout::Interactive).await;
    answer.map_err(|error| CommandError::App(Box::new(error)))
}
