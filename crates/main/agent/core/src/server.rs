//! The server the agents connect to.
//!
//! `kangentic-mcp-server` speaks the protocol and `kangentic-agent-mcp-http` has the tools. Here is which caller gets
//! which of them, and the server's life: [`AgentServer`].

use std::sync::Arc;

use kangentic_agent_mcp_http::tools::session_send::SessionSends;
use kangentic_mcp_server::{EarlierServer, McpServer, NetworkConfig, StartError};
use tokio::runtime::Handle;

pub mod connection_check;
mod live_app;
mod tools_of_caller;

pub use live_app::{LiveApp, ServerSessions};
pub use tools_of_caller::{
    AgentServerParts, BrowserConfigReader, BrowserParts, CapturePlaces, DevtoolsRegister,
    LiveAppReader, ProjectsOfRequest,
};

use tools_of_caller::ToolsOfCaller;

/// `McpHttpServerHandle`: where the server that runs now is.
#[derive(Clone, PartialEq, Eq)]
pub struct McpServerAddress {
    /// `http://127.0.0.1:<port>/mcp`
    pub base_url: String,
    /// New at each start of the app, unless agents of the app before it work on. A client sends it as
    /// `X-Kangentic-Token`.
    pub token: String,
}

impl McpServerAddress {
    /// `urlForProject(projectId)`
    #[must_use]
    pub fn url_for_project(&self, project_id: &str) -> String {
        format!("{}/{project_id}", self.base_url)
    }
}

/// `startMcpHttpServer`: the running server. It ends when this is closed or dropped.
pub struct AgentServer {
    server: McpServer,
    tools: Arc<ToolsOfCaller>,
}

impl AgentServer {
    /// Listens on a free port. The app does this before it opens its window.
    ///
    /// # Errors
    /// When the address cannot be listened on. The app goes on without the server, and keeps why in
    /// [`McpServerStartFailure`](crate::server_start_failure::McpServerStartFailure).
    pub async fn start(
        parts: AgentServerParts,
        network: &NetworkConfig,
    ) -> Result<Self, StartError> {
        let tools = Arc::new(ToolsOfCaller::new(parts, Handle::current()));
        let server = McpServer::start(Arc::clone(&tools) as _, network).await?;
        Ok(Self { server, tools })
    }

    /// Listens where the server of an earlier app did, and takes its token. So an agent that worked on while the app was
    /// replaced goes on with the address it has.
    ///
    /// # Errors
    /// As [`Self::start`], and when another program has the port by now.
    pub async fn start_again(
        parts: AgentServerParts,
        network: &NetworkConfig,
        earlier: EarlierServer,
    ) -> Result<Self, StartError> {
        let tools = Arc::new(ToolsOfCaller::new(parts, Handle::current()));
        let server = McpServer::start_again(Arc::clone(&tools) as _, network, earlier).await?;
        Ok(Self { server, tools })
    }

    #[must_use]
    pub fn address(&self) -> McpServerAddress {
        McpServerAddress {
            base_url: self.server.base_url().to_owned(),
            token: self.server.token().to_owned(),
        }
    }

    /// The messages from one agent to another. `None` until the first agent called.
    ///
    /// The original's listen to the session manager. Here the session manager tells them of each `activity` and
    /// `exit`, before it sends the [`SessionChange`](kangentic_agent_mcp_http::tools::agent_sessions::SessionChange).
    #[must_use]
    pub fn sends(&self) -> Option<Arc<SessionSends>> {
        self.tools.sends()
    }

    /// Lets go of the messages that wait, then of every connection. It waits for nothing, so the app can quit.
    pub fn close(&self) {
        self.tools.dispose_sends();
        self.server.close();
    }
}

impl Drop for AgentServer {
    fn drop(&mut self) {
        self.close();
    }
}

impl std::fmt::Debug for McpServerAddress {
    /// The token stays out of a log.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut shown = formatter.debug_struct("McpServerAddress");
        shown
            .field("base_url", &self.base_url)
            .finish_non_exhaustive()
    }
}
