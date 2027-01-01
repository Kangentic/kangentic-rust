//! What the messages ask of the agents and of the server they connect to, as `kangentic-agent-core` has them.

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_core::adapter::Feature;
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_agent_core::server::McpServerAddress;
use kangentic_agent_core::server::connection_check::{
    ConnectionCheck, ConnectionQuestion as ServerQuestion, wsl_distros_of_cli_paths,
};
use kangentic_agent_core::server_start_failure::McpServerStartFailure;
use kangentic_shared_types::McpConnectionCheck;

use crate::app::Failure;
use crate::mcp_server::{ConnectionChecks, ConnectionQuestion};
use crate::projects::ProjectAgents;
use crate::projects::project_relocate::RelocatedAgents;

/// The real [`ConnectionChecks`].
#[derive(Clone)]
pub struct AppConnectionChecks {
    pub check: Rc<ConnectionCheck>,
    /// Comes back once the start of the server was tried. The original has no window before that, so nobody asks earlier.
    pub start_tried: Rc<dyn Fn() -> LocalBoxFuture<'static, ()>>,
    /// `mcpServerHandle`. `None` while the server does not run.
    pub server: Rc<dyn Fn() -> Option<McpServerAddress>>,
    pub start_failure: Arc<McpServerStartFailure>,
    pub agents: AgentRegistry,
    pub platform: Platform,
    /// Broadcasts `IPC.MCP_SERVER_CONNECTION_FAILED` with this error to every window.
    pub announce: Rc<dyn Fn(&str)>,
}

impl ConnectionChecks for AppConnectionChecks {
    fn distros_of(&self, cli_paths: &IndexMap<String, Option<String>>) -> Vec<String> {
        let paths = cli_paths
            .iter()
            .map(|(agent, path)| (agent.as_str(), path.as_deref()));
        let supports_wsl = |agent: &str| {
            let adapter = self.agents.get(agent);
            adapter.is_some_and(|adapter| adapter.has(Feature::SupportsWslCli))
        };
        wsl_distros_of_cli_paths(paths, supports_wsl, self.platform)
    }

    fn check(
        &self,
        question: ConnectionQuestion,
    ) -> LocalBoxFuture<'static, Result<McpConnectionCheck, Failure>> {
        let parts = self.clone();
        Box::pin(async move {
            (parts.start_tried)().await;
            let (server, start_failure) = ((parts.server)(), parts.start_failure.get());
            let checked = parts.check.check(ServerQuestion {
                server: server.as_ref(),
                start_failure: start_failure.as_deref(),
                project_id: question.project_id.as_deref(),
                distros: &question.distros,
                start_stopped_distros: question.start_stopped_distros,
            });
            Ok(checked.await)
        })
    }

    fn connection_failed(&self, error: &str) {
        (self.announce)(error);
    }
}

impl ProjectAgents for AgentRegistry {
    fn has(&self, agent: &str) -> bool {
        Self::has(self, agent)
    }

    fn remove_hooks(&self, directory: &str) -> Result<(), Failure> {
        for adapter in self.adapters() {
            adapter.remove_hooks(directory, None);
        }
        Ok(())
    }
}

impl RelocatedAgents for AgentRegistry {
    fn names(&self) -> Vec<String> {
        self.list().into_iter().map(str::to_owned).collect()
    }

    fn tell(
        &self,
        agent: &str,
        old_path: &str,
        new_path: &str,
    ) -> Option<LocalBoxFuture<'static, Result<(), Failure>>> {
        let told = self.get(agent)?.on_project_relocated(old_path, new_path)?;
        Some(Box::pin(async move { Ok(told.await?) }))
    }
}

impl fmt::Debug for AppConnectionChecks {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppConnectionChecks")
            .finish_non_exhaustive()
    }
}
