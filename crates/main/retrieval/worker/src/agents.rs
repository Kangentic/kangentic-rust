//! What the worker asks of the agents' adapters.

use std::pin::Pin;
use std::sync::Arc;

use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTargets};
use kangentic_agent_core::adapter::{AgentAdapter, Feature};
pub use kangentic_agent_core::adapter::{Conversation, ParsedTranscriptWindow, WindowRequest};
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_retrieval_index::remote_targets::RemoteExecutionAgents;
use kangentic_shared_types::ResolvedExecutionTarget;

/// Says whether a place can be read without starting anything (`mayReadPlaceUnattended`).
pub trait Places: Send + Sync {
    fn may_read<'a>(
        &'a self,
        place: Option<&'a CliPlace>,
    ) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>>;
}

impl Places for CliTargets {
    fn may_read<'a>(
        &'a self,
        place: Option<&'a CliPlace>,
    ) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
        Box::pin(self.may_read_place_unattended(place))
    }
}

/// The worker's own adapters, which are not the ones the app starts agents with.
#[derive(Clone)]
pub struct WorkerAgents {
    pub registry: Arc<AgentRegistry>,
    pub places: Arc<dyn Places>,
}

impl WorkerAgents {
    /// The adapter of the agent that runs sessions of this type.
    #[must_use]
    pub fn of_session(&self, session_type: &str) -> Option<&dyn AgentAdapter> {
        self.registry
            .get_by_session_type(session_type)
            .map(|adapter| &**adapter)
    }

    #[must_use]
    pub fn named(&self, agent: &str) -> Option<&dyn AgentAdapter> {
        self.registry.get(agent).map(|adapter| &**adapter)
    }

    /// Whether this agent's conversations can be read a part at a time. Only those are archived.
    pub(crate) fn reads_windows(&self, session_type: &str) -> bool {
        self.of_session(session_type)
            .is_some_and(|adapter| adapter.has(Feature::ParsesTranscriptWindow))
    }

    /// Where the agent keeps the conversation. None when it is not there, or cannot be looked for.
    pub(crate) async fn locate(
        &self,
        session_type: &str,
        conversation: &Conversation,
    ) -> Option<String> {
        let adapter = self.of_session(session_type)?;
        let located = adapter.locate_session_history_file(conversation.clone());
        located.await.ok().flatten()
    }

    pub(crate) async fn read_window(
        &self,
        session_type: &str,
        conversation: &Conversation,
        window: WindowRequest,
    ) -> Result<ParsedTranscriptWindow, Caught> {
        let read = self
            .of_session(session_type)
            .and_then(|adapter| adapter.parse_transcript_window(conversation.clone(), window));
        match read {
            Some(read) => read.await,
            // The archive asks only an agent that reads windows.
            None => Ok(ParsedTranscriptWindow::default()),
        }
    }
}

impl RemoteExecutionAgents for WorkerAgents {
    fn names(&self) -> Vec<String> {
        self.registry
            .list()
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    fn known_targets(&self, agent: &str) -> Vec<(String, ResolvedExecutionTarget)> {
        self.named(agent)
            .and_then(AgentAdapter::remote_execution)
            .map(|remote| remote.known_targets())
            .unwrap_or_default()
    }

    fn adopt_targets(&self, agent: &str, targets: Vec<(String, ResolvedExecutionTarget)>) {
        if let Some(remote) = self.named(agent).and_then(AgentAdapter::remote_execution) {
            remote.adopt_targets(targets);
        }
    }
}
