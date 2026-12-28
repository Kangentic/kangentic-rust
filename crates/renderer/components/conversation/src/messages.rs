//! What the conversation asks the core.

use kangentic_core_link::Request;
use kangentic_shared_types::{
    TaskReportRouteColumn, TranscriptGetRequest, TranscriptLocateRequest, TranscriptLocateResponse,
    TranscriptPageRequest, TranscriptPageResponse, TranscriptTimelineRequest, TranscriptTimelineResponse,
    TranscriptsGetResult, ipc,
};
use serde::{Deserialize, Serialize};

/// `transcripts.get`: the end of a task's conversation, or what changed in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GetTranscript {
    pub input: TranscriptGetRequest,
}

impl Request for GetTranscript {
    const NAME: &'static str = ipc::TRANSCRIPT_GET;
    type Answer = TranscriptsGetResult;
}

/// `transcripts.page`: a page of the history before that end.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GetTranscriptPage {
    pub input: TranscriptPageRequest,
}

impl Request for GetTranscriptPage {
    const NAME: &'static str = ipc::TRANSCRIPT_PAGE;
    type Answer = TranscriptPageResponse;
}

/// `transcripts.locate`: the page one turn is on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LocateTranscriptTurn {
    pub input: TranscriptLocateRequest,
}

impl Request for LocateTranscriptTurn {
    const NAME: &'static str = ipc::TRANSCRIPT_LOCATE;
    type Answer = TranscriptLocateResponse;
}

/// `transcripts.timeline`: the times along a conversation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GetTranscriptTimeline {
    pub input: TranscriptTimelineRequest,
}

impl Request for GetTranscriptTimeline {
    const NAME: &'static str = ipc::TRANSCRIPT_TIMELINE;
    type Answer = TranscriptTimelineResponse;
}

/// `sessions.getTaskRoute`: the columns a task was in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetTaskRoute {
    pub project_id: String,
    pub task_id: String,
}

impl Request for GetTaskRoute {
    const NAME: &'static str = ipc::SESSION_GET_TASK_ROUTE;
    type Answer = Vec<TaskReportRouteColumn>;
}
