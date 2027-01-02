//! What the phone link asks the search worker about a conversation. The worker reads the files of the agents, and
//! keeps what each phone was sent ([`TranscriptSync`](crate::handlers::transcript_sync::TranscriptSync)).

use std::cell::Cell;
use std::sync::Arc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_agent_core::project_context::LiveAgents;
use kangentic_agent_core::transcripts::SessionFacts;
use kangentic_agent_launch::running_work::{LiveSessions, live_session_facts};
use kangentic_protocol::events::payloads::{
    TranscriptEventPayload, parse_transcript_event_payload,
};
use kangentic_retrieval_index::remote_targets::{RemoteTargets, collect_remote_targets};
use kangentic_retrieval_index::worker::calls::{
    CallTimeout, RetrievalCalls, RetrievalRequest, call, notify,
};
use kangentic_shared_domain::sessions::is_command_terminal_session;
use kangentic_shared_types::StoredCliTarget;
use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::app::Asked;
use crate::phone_sessions::PhoneSessions;

/// The sessions with their agents.
struct Live<'a> {
    sessions: &'a dyn PhoneSessions,
    agents: &'a dyn LiveAgents,
}

impl LiveSessions for Live<'_> {
    type CliTarget = StoredCliTarget;

    fn session_type(&self, session_id: &str) -> Option<String> {
        let agent = self.sessions.agent_name(session_id)?;
        self.agents.session_type(&agent)
    }

    fn cli_target(&self, session_id: &str) -> Option<StoredCliTarget> {
        self.sessions.cli_target(session_id)
    }

    fn transcript_path(&self, session_id: &str) -> Option<String> {
        self.sessions.transcript_path(session_id)
    }
}

/// Whose conversation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationOwner {
    pub project_id: String,
    pub session_id: String,
    /// Where the conversation is looked for when the session has none of its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    /// Where a Command Terminal's conversation is now ([`Transcripts::command_terminal`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command_terminal: Option<SessionFacts>,
}

/// `transcript.window`: the newest entries before an index.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptWindowRequest {
    #[serde(flatten)]
    pub owner: ConversationOwner,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before_index: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
    pub remote_targets: RemoteTargets,
}

impl RetrievalRequest for TranscriptWindowRequest {
    const METHOD: &'static str = "transcript.window";
    /// A `TranscriptWindowResponse`, which goes to the phone as it is.
    type Answer = Value;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SyncMode {
    /// The phone reads what is there now by itself.
    Seed,
    /// What came since.
    Diff,
}

/// `transcript.mobileSync`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptSyncRequest {
    /// Names one subscription of one phone. The worker keeps what that one was sent. A `Diff` for a name it does not
    /// know, because it was started again, is answered with a reset.
    pub sync_id: String,
    #[serde(flatten)]
    pub owner: ConversationOwner,
    pub mode: SyncMode,
    pub remote_targets: RemoteTargets,
}

fn payloads<'de, From: Deserializer<'de>>(
    from: From,
) -> Result<Vec<TranscriptEventPayload>, From::Error> {
    let payloads = Vec::<Value>::deserialize(from)?;
    let read = payloads.iter().map(parse_transcript_event_payload);
    read.collect::<Result<_, _>>().map_err(From::Error::custom)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranscriptChanges {
    #[serde(deserialize_with = "payloads")]
    pub payloads: Vec<TranscriptEventPayload>,
    /// The last thing the agent said, shortened.
    pub preview: Option<String>,
}

impl RetrievalRequest for TranscriptSyncRequest {
    const METHOD: &'static str = "transcript.mobileSync";
    type Answer = TranscriptChanges;
}

/// `transcript.mobileRelease`: the subscription ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptReleaseRequest {
    pub sync_id: String,
}

impl RetrievalRequest for TranscriptReleaseRequest {
    const METHOD: &'static str = "transcript.mobileRelease";
    type Answer = ();
}

/// Asks the worker. There is one of these in the app, because it numbers the subscriptions.
pub struct Transcripts {
    worker: Arc<dyn RetrievalCalls>,
    agents: Arc<dyn LiveAgents>,
    last_sync_number: Cell<u64>,
}

impl Transcripts {
    #[must_use]
    pub fn new(worker: Arc<dyn RetrievalCalls>, agents: Arc<dyn LiveAgents>) -> Self {
        Self {
            worker,
            agents,
            last_sync_number: Cell::default(),
        }
    }

    /// Where the conversation of a live Command Terminal is. `None` for every other session, which has a record the
    /// worker finds.
    ///
    /// It is asked again for each read: an agent can have its session id only after the phone subscribed, and
    /// `/clear` takes a terminal to another one.
    #[must_use]
    pub fn command_terminal(
        &self,
        sessions: &dyn PhoneSessions,
        session_id: &str,
    ) -> Option<SessionFacts> {
        let session = sessions
            .session(session_id)
            .filter(is_command_terminal_session)?;
        let agents = &*self.agents;
        Some(live_session_facts(&Live { sessions, agents }, session).into())
    }

    /// A name for a subscription. Another one each time.
    pub fn new_sync_id(&self, session_id: &str) -> String {
        let number = self.last_sync_number.get() + 1;
        self.last_sync_number.set(number);
        format!("{session_id}:{number}")
    }

    /// The question is on its way when this returns, here and below.
    #[must_use]
    pub fn window(
        &self,
        owner: ConversationOwner,
        before_index: Option<u64>,
        limit: Option<u64>,
    ) -> LocalBoxFuture<'static, Asked<Value>> {
        let request = TranscriptWindowRequest {
            owner,
            before_index,
            limit,
            remote_targets: collect_remote_targets(&*self.agents),
        };
        let asked = call(&*self.worker, &request, CallTimeout::Interactive);
        async { Ok(asked.await?) }.boxed_local()
    }

    #[must_use]
    pub fn sync(
        &self,
        sync_id: &str,
        owner: ConversationOwner,
        mode: SyncMode,
    ) -> LocalBoxFuture<'static, Asked<TranscriptChanges>> {
        let request = TranscriptSyncRequest {
            sync_id: sync_id.to_owned(),
            owner,
            mode,
            remote_targets: collect_remote_targets(&*self.agents),
        };
        let asked = call(&*self.worker, &request, CallTimeout::Interactive);
        async { Ok(asked.await?) }.boxed_local()
    }

    /// Lets the worker forget a subscription. One that does not run has nothing to forget.
    pub fn release(&self, sync_id: &str) {
        let request = TranscriptReleaseRequest {
            sync_id: sync_id.to_owned(),
        };
        notify(&*self.worker, &request);
    }
}
