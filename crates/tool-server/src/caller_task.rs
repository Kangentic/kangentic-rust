//! `caller-task.ts`: which task or Command Terminal a call comes from.

use kangentic_shared_domain::browser::{command_terminal_browser_owner, design_agent_browser_owner};

/// The sessions that run now, as far as a caller is looked up in them.
pub trait CallerSessions: Send + Sync {
    /// The task the session works on.
    fn task_of(&self, session_id: &str) -> Option<String>;
    /// The place of the session in the Command Terminal panel.
    fn command_terminal_slot(&self, session_id: &str) -> Option<String>;
    /// The task the session is the Design agent of.
    fn design_agent_for(&self, session_id: &str) -> Option<String>;
    /// What the owner named the Command Terminal in that place.
    fn command_terminal_name(&self, project_id: &str, slot: &str) -> Option<String>;
}

/// Who calls. Everything is `None` for a caller outside the app.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct McpCaller {
    pub task_id: Option<String>,
    pub command_terminal_slot: Option<String>,
    pub design_agent_for: Option<String>,
}

fn filled(text: Option<String>) -> Option<String> {
    text.filter(|text| !text.is_empty())
}

#[must_use]
pub fn resolve_mcp_caller(
    caller_session_id: Option<&str>,
    sessions: Option<&dyn CallerSessions>,
) -> McpCaller {
    let (Some(session_id), Some(sessions)) = (caller_session_id.filter(|id| !id.is_empty()), sessions) else {
        return McpCaller::default();
    };
    if let Some(slot) = filled(sessions.command_terminal_slot(session_id)) {
        return McpCaller {
            command_terminal_slot: Some(slot),
            ..McpCaller::default()
        };
    }
    let Some(task_id) = filled(sessions.task_of(session_id)) else {
        return McpCaller::default();
    };
    McpCaller {
        task_id: Some(task_id),
        command_terminal_slot: None,
        design_agent_for: filled(sessions.design_agent_for(session_id)),
    }
}

#[must_use]
pub fn resolve_caller_task_id(
    caller_session_id: Option<&str>,
    sessions: Option<&dyn CallerSessions>,
) -> Option<String> {
    resolve_mcp_caller(caller_session_id, sessions).task_id
}

/// Whose Browser pane the caller drives.
#[must_use]
pub fn caller_browser_owner(project_id: &str, caller: &McpCaller) -> Option<String> {
    if let Some(slot) = &caller.command_terminal_slot {
        return Some(command_terminal_browser_owner(project_id, slot));
    }
    if let Some(task_id) = &caller.design_agent_for {
        return Some(design_agent_browser_owner(task_id));
    }
    caller.task_id.clone()
}
