//! Which board tools a phone may use, and for which of its two verbs.

use kangentic_mobile_protocol::capabilities::board_tools::{BoardToolReadName, BoardToolWriteName};
use kangentic_tool_commands::COMMANDS;

/// `BoardToolAccess`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoardToolAccess {
    /// `board-tool-read`
    Read,
    /// `board-tool-write`
    Mutate,
}

impl BoardToolAccess {
    /// The name of the verb.
    #[must_use]
    pub const fn verb(self) -> &'static str {
        match self {
            Self::Read => "board-tool-read",
            Self::Mutate => "board-tool-write",
        }
    }
}

/// Commands no phone may use, whatever the protocol's lists come to say. A command in neither place is refused
/// too.
pub const MOBILE_EXCLUDED_BOARD_TOOLS: &[&str] = &[
    "query_db",
    "create_column",
    "delete_column",
    // Phones move a task with a verb of their own, and read the board with another.
    "move_task",
    "reorder_tasks",
    "list_tasks",
    "list_columns",
    "list_backlog",
    "reserve_dev_ports",
    "check_dev_ports",
    "switch_account",
    "link_issue",
    "list_prompts",
    "create_prompt",
    "update_prompt",
    "delete_prompt",
    "list_automations",
    "set_automations",
    "get_automation_runs",
    "run_automation",
    "save_workflow",
    "rename_workflow",
    "start_workflow",
    "add_workflow_task",
    "link_workflow_tasks",
    "unlink_workflow_tasks",
    "set_task_route",
    "remove_from_workflow",
    "send_workflow_task_to_todo",
    "request_project_access",
    "delete_workflow",
    "artifact_save",
    "artifact_original",
    "artifact_kit",
    "artifact_list",
    "artifact_read",
    "artifact_picture",
    "artifact_rename",
    "artifact_delete",
    "artifact_open",
    "artifact_notes",
    "design_guide",
];

/// `MOBILE_BOARD_TOOL_ACCESS`
#[must_use]
pub fn mobile_board_tool_access(tool: &str) -> Option<BoardToolAccess> {
    if BoardToolReadName::from_wire(tool).is_some() {
        Some(BoardToolAccess::Read)
    } else if BoardToolWriteName::from_wire(tool).is_some() {
        Some(BoardToolAccess::Mutate)
    } else {
        None
    }
}

/// Whether a phone may use the tool at all.
#[must_use]
pub fn is_known_mobile_board_tool(tool: &str) -> bool {
    COMMANDS.contains(&tool)
        && !MOBILE_EXCLUDED_BOARD_TOOLS.contains(&tool)
        && mobile_board_tool_access(tool).is_some()
}

#[must_use]
pub fn is_board_tool_allowed(tool: &str, access: BoardToolAccess) -> bool {
    is_known_mobile_board_tool(tool) && mobile_board_tool_access(tool) == Some(access)
}
