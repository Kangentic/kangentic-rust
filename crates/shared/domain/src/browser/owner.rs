//! Who a Browser pane belongs to. A task's pane has the task's id as its key, the others a prefix.

use kangentic_shared_types::text_enum;

const COMMAND_TERMINAL_OWNER_PREFIX: &str = "command-terminal::";
const DESIGN_AGENT_OWNER_PREFIX: &str = "design-agent::";

text_enum! {
    pub enum BrowserOwnerKind {
        Task = "task",
        CommandTerminal = "command-terminal",
        DesignAgent = "design-agent",
    }
}

/// The key of the pane a task's Design agent drives.
#[must_use]
pub fn design_agent_browser_owner(task_id: &str) -> String {
    format!("{DESIGN_AGENT_OWNER_PREFIX}{task_id}")
}

#[must_use]
pub fn is_design_agent_browser_owner(owner_key: &str) -> bool {
    owner_key.starts_with(DESIGN_AGENT_OWNER_PREFIX)
}

/// The task a Design agent's key names.
#[must_use]
pub fn parse_design_agent_browser_owner(owner_key: &str) -> Option<&str> {
    owner_key
        .strip_prefix(DESIGN_AGENT_OWNER_PREFIX)
        .filter(|task_id| !task_id.is_empty())
}

/// The key of a Command Terminal's pane.
#[must_use]
pub fn command_terminal_browser_owner(project_id: &str, slot: &str) -> String {
    format!("{COMMAND_TERMINAL_OWNER_PREFIX}{project_id}::{slot}")
}

#[must_use]
pub fn is_command_terminal_browser_owner(owner_key: &str) -> bool {
    owner_key.starts_with(COMMAND_TERMINAL_OWNER_PREFIX)
}

/// The Command Terminal a key names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CommandTerminalOwner<'a> {
    pub project_id: &'a str,
    pub slot: &'a str,
}

#[must_use]
pub fn parse_command_terminal_browser_owner(owner_key: &str) -> Option<CommandTerminalOwner<'_>> {
    let (project_id, slot) = owner_key
        .strip_prefix(COMMAND_TERMINAL_OWNER_PREFIX)?
        .rsplit_once("::")?;
    (!project_id.is_empty() && !slot.is_empty())
        .then_some(CommandTerminalOwner { project_id, slot })
}

#[must_use]
pub fn browser_owner_kind(owner_key: &str) -> BrowserOwnerKind {
    if is_command_terminal_browser_owner(owner_key) {
        BrowserOwnerKind::CommandTerminal
    } else if is_design_agent_browser_owner(owner_key) {
        BrowserOwnerKind::DesignAgent
    } else {
        BrowserOwnerKind::Task
    }
}
