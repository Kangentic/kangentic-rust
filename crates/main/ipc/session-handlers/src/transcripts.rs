//! `transcripts.ts`: what the conversation viewer reads. The search worker reads the conversations, so that a long one
//! never holds up the app.

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_agent_core::project_context::AppAgents;
use kangentic_retrieval_index::remote_targets::{
    RemoteExecutionAgents, RemoteTargets, collect_remote_targets,
};
use kangentic_retrieval_index::worker::calls::{
    CallError, CallTimeout, RetrievalCalls, RetrievalRequest, call,
};
use kangentic_shared_types::{
    ConversationSessionMeta, Number, StringEnum, TranscriptGetRequest, TranscriptGetResponse,
    TranscriptLocateRequest, TranscriptLocateResponse, TranscriptPageDirection,
    TranscriptPageRequest, TranscriptPageResponse, TranscriptPageUnavailableReason,
    TranscriptSource, TranscriptTimelineRequest, TranscriptTimelineResponse,
    TranscriptUnavailableReason,
};
use serde::Serialize;
use serde_json::Value;

use crate::app::{Failure, HANDLER_STEP, ProjectRepos, Reports, Sessions};

/// `transcript.task`
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadTaskTranscript {
    pub project_id: String,
    pub session_id: String,
    /// The task of a session that has no row yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub known_revision: Option<Number>,
    pub remote_targets: RemoteTargets,
}

impl RetrievalRequest for ReadTaskTranscript {
    const METHOD: &'static str = "transcript.task";
    /// JSON, which goes to the page as it is.
    type Answer = String;
}

/// `transcript.page`
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadTranscriptPage {
    pub project_id: String,
    pub request: TranscriptPageRequest,
    pub remote_targets: RemoteTargets,
}

impl RetrievalRequest for ReadTranscriptPage {
    const METHOD: &'static str = "transcript.page";
    /// JSON, which goes to the page as it is.
    type Answer = String;
}

/// `transcript.locate`
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocateTranscriptTurn {
    pub project_id: String,
    pub request: TranscriptLocateRequest,
    pub remote_targets: RemoteTargets,
}

impl RetrievalRequest for LocateTranscriptTurn {
    const METHOD: &'static str = "transcript.locate";
    /// JSON, which goes to the page as it is.
    type Answer = String;
}

/// `transcript.timeline`
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadTranscriptTimeline {
    pub project_id: String,
    pub request: TranscriptTimelineRequest,
    pub remote_targets: RemoteTargets,
}

impl RetrievalRequest for ReadTranscriptTimeline {
    const METHOD: &'static str = "transcript.timeline";
    type Answer = TranscriptTimelineResponse;
}

/// `agentRegistry`, for the name an agent is shown by.
pub trait AgentNames {
    /// `getBySessionType(sessionType)?.displayName`
    fn display_name(&self, session_type: &str) -> Option<String>;
}

impl AgentNames for AppAgents {
    fn display_name(&self, session_type: &str) -> Option<String> {
        let agent = self.0.get_by_session_type(session_type)?;
        Some(agent.facts().display_name.to_owned())
    }
}

fn text(value: &Value) -> Option<String> {
    let text = value.as_str().filter(|text| !text.is_empty());
    text.map(str::to_owned)
}

/// `optionalPosition`
fn position(value: &Value) -> Option<Number> {
    let position = value.as_f64().filter(|position| *position >= 0.0)?;
    Some(Number::new(position.floor()))
}

/// `validPageRequest`: only what a page may ask with, and `None` for what is no request.
fn page_request(request: &Value) -> Option<TranscriptPageRequest> {
    Some(TranscriptPageRequest {
        project_id: None,
        conversation_id: text(&request["conversationId"])?,
        direction: TranscriptPageDirection::from_text(request["direction"].as_str()?)?,
        cursor: text(&request["cursor"]),
        position: position(&request["position"]),
        until_position: position(&request["untilPosition"]),
        source_token: text(&request["sourceToken"]),
        request_key: text(&request["requestKey"]),
    })
}

fn locate_request(request: &Value) -> Option<TranscriptLocateRequest> {
    let number = |name: &str| request[name].as_f64();
    let whole = |number: &f64| number.fract() == 0.0;
    Some(TranscriptLocateRequest {
        project_id: None,
        session_id: request["sessionId"].as_str()?.to_owned(),
        turn_uuid: request["turnUuid"].as_str()?.to_owned(),
        request_key: text(&request["requestKey"]),
        turn_ts: Some(number("turnTs").map(Number::new)),
        chunk_id: Some(number("chunkId").filter(whole).map(Number::new)),
    })
}

fn timeline_request(request: &Value) -> Option<TranscriptTimelineRequest> {
    Some(TranscriptTimelineRequest {
        project_id: None,
        conversation_id: text(&request["conversationId"])?,
        request_key: text(&request["requestKey"]),
    })
}

/// `registerTranscriptHandlers`
#[derive(Clone)]
pub struct TranscriptMessages {
    pub repos: ProjectRepos,
    pub sessions: Rc<dyn Sessions>,
    pub retrieval: Arc<dyn RetrievalCalls>,
    pub remote_agents: Rc<dyn RemoteExecutionAgents>,
    pub names: Rc<dyn AgentNames>,
    pub reports: Rc<dyn Reports>,
}

impl TranscriptMessages {
    /// The project a page names, or else the one that is open.
    fn project(&self, named: Option<&str>) -> Option<String> {
        let project_id = named.map(str::to_owned).or_else(|| self.repos.open.id());
        project_id.filter(|id| !id.is_empty())
    }

    fn project_of(&self, request: &Value) -> Option<String> {
        self.project(request["projectId"].as_str())
    }

    fn remote_targets(&self) -> RemoteTargets {
        collect_remote_targets(&*self.remote_agents)
    }

    /// Reports a read that failed, and gives the reason for the page.
    fn unavailable(
        &self,
        error: &CallError,
        step: &'static str,
    ) -> TranscriptPageUnavailableReason {
        self.reports.report(
            HANDLER_STEP,
            error,
            &[("area", "transcripts"), ("step", step)],
            &[],
        );
        if error.is_unavailable() {
            TranscriptPageUnavailableReason::WorkerUnavailable
        } else {
            TranscriptPageUnavailableReason::ReadFailed
        }
    }

    /// `IPC.TRANSCRIPT_GET`: the end of a task's conversation, as JSON.
    ///
    /// # Errors
    /// When the worker is not there, or cannot read it.
    pub async fn get(&self, request: &TranscriptGetRequest) -> Result<String, Failure> {
        let named = request.project_id.as_ref().and_then(Option::as_deref);
        let Some(project_id) = self.project(named) else {
            let nothing = TranscriptGetResponse {
                session_id: request.session_id.clone(),
                task_id: None,
                task_title: "(unknown task)".to_owned(),
                agent_name: String::new(),
                started_at: String::new(),
                session_status: None,
                source: TranscriptSource::None,
                source_path: None,
                entries: Vec::new(),
                degraded: false,
                unavailable_reason: Some(TranscriptUnavailableReason::FileMissing),
                sessions: Vec::new(),
                revision: Number::ZERO,
                archived_agent_name: None,
                conversations: None,
            };
            return Ok(serde_json::to_string(&nothing)?);
        };
        let session = self.sessions.get(&request.session_id);
        let read = ReadTaskTranscript {
            project_id,
            session_id: request.session_id.clone(),
            task_id: session
                .map(|session| session.task_id)
                .filter(|task_id| !task_id.is_empty()),
            known_revision: request.known_revision,
            remote_targets: self.remote_targets(),
        };
        Ok(call(&*self.retrieval, &read, CallTimeout::Interactive).await?)
    }

    /// `IPC.TRANSCRIPT_PAGE`: a part of the earlier history, as JSON.
    ///
    /// # Errors
    /// Never in practice: a read that fails is an answer too.
    pub async fn page(&self, request: &Value) -> Result<String, Failure> {
        let project_id = self.project_of(request);
        let Some((project_id, request)) = project_id.zip(page_request(request)) else {
            let reason = TranscriptPageUnavailableReason::NotFound;
            return Ok(serde_json::to_string(
                &TranscriptPageResponse::Unavailable { reason },
            )?);
        };
        let read = ReadTranscriptPage {
            project_id,
            request,
            remote_targets: self.remote_targets(),
        };
        match call(&*self.retrieval, &read, CallTimeout::Interactive).await {
            Ok(page) => Ok(page),
            Err(error) => {
                let reason = self.unavailable(&error, "page_read");
                Ok(serde_json::to_string(
                    &TranscriptPageResponse::Unavailable { reason },
                )?)
            }
        }
    }

    /// `IPC.TRANSCRIPT_LOCATE`: the part of the earlier history that has a turn in it, as JSON.
    ///
    /// # Errors
    /// Never in practice: a read that fails is an answer too.
    pub async fn locate(&self, request: &Value) -> Result<String, Failure> {
        let project_id = self.project_of(request);
        let Some((project_id, request)) = project_id.zip(locate_request(request)) else {
            return Ok(serde_json::to_string(&TranscriptLocateResponse::NotFound)?);
        };
        let read = LocateTranscriptTurn {
            project_id,
            request,
            remote_targets: self.remote_targets(),
        };
        match call(&*self.retrieval, &read, CallTimeout::Interactive).await {
            Ok(found) => Ok(found),
            Err(error) => {
                let reason = self.unavailable(&error, "locate_read");
                Ok(serde_json::to_string(
                    &TranscriptLocateResponse::Unavailable { reason },
                )?)
            }
        }
    }

    /// `IPC.TRANSCRIPT_TIMELINE`: when the parts of a conversation were written.
    pub async fn timeline(&self, request: &Value) -> TranscriptTimelineResponse {
        let project_id = self.project_of(request);
        let Some((project_id, request)) = project_id.zip(timeline_request(request)) else {
            let reason = TranscriptPageUnavailableReason::NotFound;
            return TranscriptTimelineResponse::Unavailable { reason };
        };
        let read = ReadTranscriptTimeline {
            project_id,
            request,
            remote_targets: self.remote_targets(),
        };
        let read = call(&*self.retrieval, &read, CallTimeout::Interactive).await;
        read.unwrap_or_else(|error| TranscriptTimelineResponse::Unavailable {
            reason: self.unavailable(&error, "timeline_read"),
        })
    }

    /// `IPC.TRANSCRIPT_LIST_SESSIONS`: a task's sessions, the newest first.
    ///
    /// # Errors
    /// When the sessions cannot be read.
    pub fn sessions_of(
        &self,
        task_id: &str,
        project_id: Option<&str>,
    ) -> Result<Vec<ConversationSessionMeta>, Failure> {
        let Some(project_id) = self.project(project_id) else {
            return Ok(Vec::new());
        };
        let repos = self.repos.of(Some(&project_id))?;
        let records = repos.sessions().list_for_task_newest_first(task_id)?;
        let sessions = records.into_iter().map(|record| ConversationSessionMeta {
            session_id: record.id,
            agent_session_id: Some(record.agent_session_id),
            agent_name: self
                .names
                .display_name(&record.session_type)
                .unwrap_or(record.session_type),
            started_at: record.started_at,
            exited_at: record.exited_at,
            isolated_swimlane_id: record.isolated_swimlane_id,
            status: record.status,
        });
        Ok(sessions.collect())
    }
}

impl fmt::Debug for TranscriptMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TranscriptMessages")
            .finish_non_exhaustive()
    }
}
