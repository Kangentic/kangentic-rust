//! `mcp-server.ts`: whether agents reach the app's MCP server, for the settings and at an agent's start.

use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_analytics::analytics::handled_report::is_defect_or_environment_failure;
use kangentic_automations::app::ErrorFacts;
use kangentic_ipc_task_lifecycle::agents::mcp_connection_watch::{
    McpConnectionWatch, McpConnectionWatchParts, McpConnections,
};
use kangentic_shared_types::{Is, McpConnectionCheck};

use crate::app::{Background, Failure, HANDLER_STEP, OpenProject, Reports, Sessions, Settings};

/// `McpConnectionCheckInput`, without what the app itself knows of the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionQuestion {
    pub project_id: Option<String>,
    pub distros: Vec<String>,
    /// Whether to check a distro that is not running, which starts it.
    pub start_stopped_distros: bool,
}

/// `mcp-connection-check.ts`, the server it checks, and the window that hears of a failure.
pub trait ConnectionChecks {
    /// `wslDistrosOfCliPaths`, for the agents of the registry that can run in WSL (`supportsWslCli`).
    fn distros_of(&self, cli_paths: &IndexMap<String, Option<String>>) -> Vec<String>;

    /// `checkMcpConnection`, with `mcpServerHandle` and `mcpServerStartFailure()`.
    fn check(
        &self,
        question: ConnectionQuestion,
    ) -> LocalBoxFuture<'static, Result<McpConnectionCheck, Failure>>;

    /// Broadcasts `IPC.MCP_SERVER_CONNECTION_FAILED`.
    fn connection_failed(&self, error: &str);
}

#[derive(Clone)]
pub struct McpServerParts {
    pub settings: Rc<dyn Settings>,
    pub open: Rc<dyn OpenProject>,
    pub sessions: Rc<dyn Sessions>,
    pub checks: Rc<dyn ConnectionChecks>,
    pub facts: Rc<dyn ErrorFacts>,
    pub background: Rc<dyn Background>,
    pub reports: Rc<dyn Reports>,
}

struct Connections(McpServerParts);

impl McpConnections for Connections {
    fn is_enabled(&self) -> bool {
        self.0.settings.global().mcp_server.enabled
    }

    fn check(
        &self,
        project_id: &str,
        distros: &[String],
    ) -> LocalBoxFuture<'static, Result<McpConnectionCheck, Failure>> {
        self.0.checks.check(ConnectionQuestion {
            project_id: Some(project_id.to_owned()),
            distros: distros.to_vec(),
            // A session runs in that distro.
            start_stopped_distros: true,
        })
    }

    fn notify(&self, error: &str) {
        self.0.checks.connection_failed(error);
    }

    fn is_defect_or_environment_failure(&self, error: &Failure) -> bool {
        is_defect_or_environment_failure(&self.0.facts.caught(&**error))
    }
}

/// `registerMcpServerHandlers`
#[derive(Clone)]
pub struct McpServerMessages {
    parts: McpServerParts,
    watch: Rc<McpConnectionWatch>,
}

impl McpServerMessages {
    #[must_use]
    pub fn new(parts: McpServerParts) -> Self {
        let watch = McpConnectionWatch::new(McpConnectionWatchParts {
            sessions: parts.sessions.clone(),
            connections: Rc::new(Connections(parts.clone())),
            background: parts.background.clone(),
            reports: parts.reports.clone(),
        });
        Self { parts, watch }
    }

    /// `IPC.MCP_SERVER_CHECK_CONNECTION`, from the distros that the open project's agents are in. `is_explicit`
    /// when the user asked. A check that cannot run answers with its error.
    pub async fn check_connection(&self, is_explicit: bool) -> McpConnectionCheck {
        let parts = &self.parts;
        let path = parts.open.path().filter(|path| !path.is_empty());
        let config = path.map_or_else(
            || parts.settings.global(),
            |path| parts.settings.effective(&path),
        );
        let checked = parts.checks.check(ConnectionQuestion {
            project_id: parts.open.id(),
            distros: parts.checks.distros_of(&config.agent.cli_paths),
            start_stopped_distros: is_explicit,
        });
        checked.await.unwrap_or_else(|error| {
            // The settings show the error, so only what nobody expects is reported.
            if is_defect_or_environment_failure(&parts.facts.caught(&*error)) {
                let tags = [("area", "mcp_watch"), ("step", "connection_check")];
                parts.reports.report(HANDLER_STEP, &*error, &tags, &[]);
            }
            McpConnectionCheck::NotConnected {
                connected: Is,
                error: error.to_string(),
            }
        })
    }

    /// The app calls this for `first-output` of the session manager.
    pub fn first_output(&self, session_id: &str) {
        self.watch.first_output(session_id);
    }
}

impl fmt::Debug for McpServerParts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("McpServerParts")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for McpServerMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("McpServerMessages")
            .finish_non_exhaustive()
    }
}
