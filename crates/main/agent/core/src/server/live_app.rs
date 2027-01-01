//! The parts of the app that are there once its window is. The server starts before them.

use std::sync::Arc;

use kangentic_agent_mcp_http::request::caller_task::CallerSessions;
use kangentic_agent_mcp_http::tools::agent_sessions::AgentSessions;
use kangentic_agent_mcp_http::tools::background_shell_tools::BackgroundShellSessions;
use kangentic_agent_mcp_http::tools::session_send::MessagePaste;
use kangentic_agent_mcp_http::tools::shell_pane_tools::ShellPanes;
use kangentic_agent_mcp_http::tools::steering_tools::{DesignAgent, HeldMessages, TaskResumes};

/// The session manager, as far as the server and its tools ask it.
pub trait ServerSessions: AgentSessions + BackgroundShellSessions + ShellPanes {
    /// `getSessionCommandCwd`: the folder the session's agent works in. A shell can start somewhere else and move
    /// there.
    fn command_cwd(&self, session_id: &str) -> Option<String>;
}

/// `McpSteeringContext`: what an agent reaches another agent with.
#[derive(Clone)]
pub struct LiveApp {
    pub sessions: Arc<dyn ServerSessions>,
    pub paste: Arc<dyn MessagePaste>,
    pub held: Arc<dyn HeldMessages>,
    pub resumes: Arc<dyn TaskResumes>,
    pub design_agent: Arc<dyn DesignAgent>,
}

/// The sessions as the browser tools see them: a Design agent acts as the task it designs for. Its own row has a
/// made-up task.
pub(super) struct ActsForItsTask(pub Arc<dyn ServerSessions>);

impl CallerSessions for ActsForItsTask {
    fn task_of(&self, session_id: &str) -> Option<String> {
        let designs_for = self.0.design_agent_for(session_id);
        designs_for.or_else(|| self.0.task_of(session_id))
    }

    fn command_terminal_slot(&self, session_id: &str) -> Option<String> {
        self.0.command_terminal_slot(session_id)
    }

    fn design_agent_for(&self, session_id: &str) -> Option<String> {
        self.0.design_agent_for(session_id)
    }

    fn command_terminal_name(&self, project_id: &str, slot: &str) -> Option<String> {
        self.0.command_terminal_name(project_id, slot)
    }
}
