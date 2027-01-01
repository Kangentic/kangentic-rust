//! The last messages of each agent, which its card shows. `kangentic-agent-core` keeps them, and asks for what it
//! needs from threads of its own.

use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::cli_target::parse_stored_cli_target;
use kangentic_agent_core::transcripts::{
    MessageTrailHost, MessageTrailTracker, ReadFacts, SessionFacts, TrailRead, TrailSession,
};
use kangentic_artifacts::artifacts::detection::ArtifactDetection;
use kangentic_ipc_task_lifecycle::tasks::task_report::ConversationFacts;
use kangentic_retrieval_index::remote_targets::{
    RemoteExecutionAgents, RemoteTargets, collect_remote_targets,
};
use kangentic_retrieval_index::worker::calls::{
    CallError, CallTimeout, RetrievalCalls, RetrievalRequest, call,
};
use kangentic_shared_types::{
    AssistantMessageTrailEntry, EventType, OrUnknown, TaskArtifactInput, ipc,
};
use serde::Serialize;
use serde_json::json;

use super::AppSessions;
use super::parts::MessageTrails;
use crate::app::Failure;
use crate::app_thread::AppThread;

/// `transcript.trailRead`
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadTrail {
    pub facts: ConversationFacts,
    pub cursor: Option<u64>,
    pub remote_targets: RemoteTargets,
}

impl RetrievalRequest for ReadTrail {
    const METHOD: &'static str = "transcript.trailRead";
    type Answer = TrailRead;
}

/// `readTrail`: what an agent wrote from `cursor` on.
///
/// # Errors
/// When the search worker is not there, or cannot read the conversation.
pub async fn read_trail(
    retrieval: &dyn RetrievalCalls,
    remote_targets: RemoteTargets,
    facts: ReadFacts,
    cursor: Option<u64>,
) -> Result<TrailRead, CallError> {
    let asked = ReadTrail {
        facts: ConversationFacts {
            session_type: facts.session_type,
            agent_session_id: facts.agent_session_id,
            cwd: facts.cwd,
            cli_target: facts.cli_target,
            transcript_path: facts.transcript_path,
        },
        cursor,
        remote_targets,
    };
    call(retrieval, &asked, CallTimeout::Interactive).await
}

impl AppSessions {
    /// `resolveSessionFacts`: which conversation a session has. A project that cannot be read is reported.
    #[must_use]
    pub fn trail_facts(&self, session_id: &str, project_id: &str) -> Option<SessionFacts> {
        let read = || -> Result<Option<SessionFacts>, Failure> {
            let repos = self.parts.repos.of(Some(project_id))?;
            let record = repos.sessions().find_by_any_id(session_id)?;
            Ok(record.map(|record| SessionFacts {
                session_type: record.session_type,
                agent_session_id: record.agent_session_id,
                cwd: record.cwd,
                cli_target: parse_stored_cli_target(record.cli_target.as_deref()),
                transcript_path: record.transcript_path,
            }))
        };
        read().unwrap_or_else(|error| {
            self.report("message_trail_facts", &*error);
            None
        })
    }

    /// `trail`: a session's agent wrote something.
    pub fn trail_changed(
        &self,
        session_id: &str,
        trail: &[AssistantMessageTrailEntry],
        project_id: &str,
    ) {
        let windows = &self.parts.windows;
        if !windows.is_closed() {
            let values = [json!(session_id), json!(trail), json!(project_id)];
            windows.broadcast(ipc::SESSION_MESSAGE_TRAIL, &values);
        }
    }
}

/// What the trails need of the app, from any thread.
#[derive(Clone)]
pub struct TrailHost {
    pub app: AppThread<AppSessions>,
    pub retrieval: Arc<dyn RetrievalCalls>,
    pub remote_agents: Arc<dyn RemoteExecutionAgents + Send + Sync>,
    pub artifacts: Arc<ArtifactDetection>,
}

impl MessageTrailHost for TrailHost {
    fn session(&self, session_id: &str) -> Option<TrailSession> {
        let session_id = session_id.to_owned();
        let session = self.app.ask(move |app| app.parts.sessions.get(&session_id));
        session.flatten().map(|session| TrailSession {
            project_id: session.project_id,
            is_transient: session.transient == Some(true),
        })
    }

    fn session_ids(&self) -> HashSet<String> {
        let ids = self.app.ask(|app| {
            let sessions = app.parts.sessions.list().into_iter();
            sessions.map(|session| session.id).collect()
        });
        ids.unwrap_or_default()
    }

    fn session_facts(&self, session_id: &str, project_id: &str) -> Option<SessionFacts> {
        let (session_id, project_id) = (session_id.to_owned(), project_id.to_owned());
        self.app
            .ask(move |app| app.trail_facts(&session_id, &project_id))
            .flatten()
    }

    async fn read_trail(&self, facts: ReadFacts, cursor: Option<u64>) -> Option<TrailRead> {
        let remote_targets = collect_remote_targets(&*self.remote_agents);
        read_trail(&*self.retrieval, remote_targets, facts, cursor)
            .await
            .ok()
    }

    fn read_landed(&self, session_id: &str) {
        let session_id = session_id.to_owned();
        self.app
            .tell(move |app| app.parts.sessions.trail_read_landed(&session_id));
    }

    fn read_dropped(&self, session_id: &str) {
        let session_id = session_id.to_owned();
        self.app
            .tell(move |app| app.parts.sessions.trail_read_dropped(&session_id));
    }

    fn trail_changed(
        &self,
        session_id: &str,
        trail: &[AssistantMessageTrailEntry],
        project_id: &str,
    ) {
        let (session_id, project_id) = (session_id.to_owned(), project_id.to_owned());
        let trail = trail.to_vec();
        self.app
            .tell(move |app| app.trail_changed(&session_id, &trail, &project_id));
    }

    fn artifact_links_found(
        &self,
        session_id: &str,
        links: &[TaskArtifactInput],
        project_id: &str,
    ) {
        self.artifacts
            .named_in_message(session_id, links.to_vec(), project_id);
    }
}

impl<Host: MessageTrailHost> MessageTrails for MessageTrailTracker<Host> {
    fn event(&self, session_id: &str, event_type: &OrUnknown<EventType>) {
        self.on_event(session_id, event_type);
    }

    fn session_changed(&self, session_id: &str) {
        self.on_session_changed(session_id);
    }

    fn session_removed(&self, session_id: &str) {
        self.on_session_removed(session_id);
    }

    fn agent_session_id(&self, session_id: &str, agent_session_id: &str) {
        self.on_agent_session_id(session_id, agent_session_id);
    }

    fn snapshot(&self) -> IndexMap<String, Vec<AssistantMessageTrailEntry>> {
        Self::snapshot(self)
    }
}

impl fmt::Debug for TrailHost {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("TrailHost").finish_non_exhaustive()
    }
}
