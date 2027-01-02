//! The agents and their accounts, as the commands behind the tools ask them.

use std::rc::Rc;
use std::sync::Arc;

use async_trait::async_trait;
use futures_util::future::LocalBoxFuture;
use kangentic_accounts::moves::task_switch::{
    TaskAccountSwitchResult, TaskAccountSwitcher, switch_task_account,
};
use kangentic_agent_commands::CommandError;
use kangentic_agent_commands::app::{Accounts, AgentHistories, HistoryAgent, StoredConversation};
use kangentic_agent_common::agent::cli::agent_detector::DetectOptions;
use kangentic_app_traits::PartError;
use kangentic_artifacts::artifacts::outside::{Agents, ArtifactAgent};
use kangentic_retrieval_index::remote_targets::RemoteExecutionAgents;
use kangentic_shared_types::ResolvedExecutionTarget;

use crate::adapter::{AgentAdapter, Conversation, Feature};
use crate::registry::AgentRegistry;

/// The registry, for three members of the commands' `App`: `agent_registry`, `remote_agents` and `histories`.
#[derive(Clone)]
pub struct AppAgents(pub Arc<AgentRegistry>);

/// One agent, asked about the artifacts it makes.
struct OneAgent(Arc<dyn AgentAdapter>);

#[async_trait]
impl ArtifactAgent for OneAgent {
    fn session_type(&self) -> String {
        self.0.facts().session_type.to_owned()
    }

    fn reads_transcripts(&self) -> bool {
        self.0.has(Feature::ParsesTranscript) || self.0.has(Feature::ParsesTranscriptWindow)
    }

    fn publishes_artifacts(&self) -> bool {
        self.0.has(Feature::ArtifactPublishing)
    }

    fn remote_cli_name(&self) -> Option<String> {
        self.0.facts().remote_cli_name.map(str::to_owned)
    }

    async fn is_installed(&self, override_path: Option<&str>) -> Result<bool, PartError> {
        let looked = self
            .0
            .detect(override_path, DetectOptions::default())
            .await?;
        Ok(looked.found)
    }
}

impl Agents for AppAgents {
    fn get(&self, name: &str) -> Option<Arc<dyn ArtifactAgent>> {
        let adapter = Arc::clone(self.0.get(name)?);
        Some(Arc::new(OneAgent(adapter)))
    }

    fn names(&self) -> Vec<String> {
        self.0.list().into_iter().map(str::to_owned).collect()
    }
}

impl RemoteExecutionAgents for AppAgents {
    fn names(&self) -> Vec<String> {
        Agents::names(self)
    }

    fn known_targets(&self, agent: &str) -> Vec<(String, ResolvedExecutionTarget)> {
        let remote = self
            .0
            .get(agent)
            .and_then(|adapter| adapter.remote_execution());
        remote.map_or_else(Vec::new, |remote| remote.known_targets())
    }

    fn adopt_targets(&self, agent: &str, targets: Vec<(String, ResolvedExecutionTarget)>) {
        if let Some(remote) = self
            .0
            .get(agent)
            .and_then(|adapter| adapter.remote_execution())
        {
            remote.adopt_targets(targets);
        }
    }
}

/// The agents, as far as the search worker is told of them with a read of a live conversation.
pub trait LiveAgents: RemoteExecutionAgents {
    /// What the sessions of an agent are filed under. `None` for an agent nobody knows.
    fn session_type(&self, agent: &str) -> Option<String>;
}

impl LiveAgents for AppAgents {
    fn session_type(&self, agent: &str) -> Option<String> {
        let adapter = self.0.get(agent)?;
        Some(adapter.facts().session_type.to_owned())
    }
}

impl AgentHistories for AppAgents {
    fn agent(&self, session_type: &str) -> Option<HistoryAgent> {
        let adapter = self.0.get_by_session_type(session_type)?;
        Some(HistoryAgent {
            name: adapter.name().to_owned(),
            display_name: adapter.facts().display_name.to_owned(),
            reads_transcripts: adapter.has(Feature::ParsesTranscript),
        })
    }

    fn locate<'a>(
        &'a self,
        session_type: &'a str,
        conversation: &'a StoredConversation,
    ) -> LocalBoxFuture<'a, Result<Option<String>, CommandError>> {
        Box::pin(async move {
            let Some(adapter) = self.0.get_by_session_type(session_type) else {
                return Ok(None);
            };
            let conversation = Conversation {
                agent_session_id: conversation.agent_session_id.clone(),
                cwd: conversation.cwd.clone(),
                place: conversation.place.clone(),
                reported_path: conversation.reported_path.clone(),
            };
            let located = adapter.locate_session_history_file(conversation).await;
            located.map_err(|error| CommandError::App(Box::new(error)))
        })
    }
}

/// The app's switcher, once it has one: `account-task-switch.ts` keeps it in a variable that the start of the app
/// fills.
pub type AccountSwitcherNow = Rc<dyn Fn() -> Option<Arc<TaskAccountSwitcher>>>;

/// The accounts agents run on.
#[derive(Clone)]
pub struct AppAccounts(pub AccountSwitcherNow);

impl Accounts for AppAccounts {
    fn switch_task<'a>(
        &'a self,
        task_id: &'a str,
        account: &'a str,
    ) -> LocalBoxFuture<'a, Result<TaskAccountSwitchResult, CommandError>> {
        Box::pin(async move {
            let switched = switch_task_account((self.0)().as_deref(), task_id, account);
            switched.map_err(|error| CommandError::App(Box::new(error)))
        })
    }
}
