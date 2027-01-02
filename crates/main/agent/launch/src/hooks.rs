//! What an adapter puts into its CLI's settings: the hooks that report to the app or answer for it, and the
//! app's MCP server.
//!
//! The original runs its hooks as `node <script>`. Here one program of the app does that work, which
//! [`AgentHook`](kangentic_agent_common::agent::hooks::hook_utils::AgentHook) names. So no hook and no
//! [`kangentic_mcp_relay`] needs the user's node, and `mcpRelayState` with its wait has no counterpart: the
//! answer would always be yes.

mod background;
mod design_edit;
mod mcp_server;
mod node;
mod plan_approval;
mod workspace_copy;

pub use background::{
    NestedHook, NestedHookEntry, SessionMcpServer, background_launch_directive,
    background_shell_hint_command_for, background_shell_hint_spec_of, background_stop_directives,
    background_tool_matcher, nested_background_shell_hint_entries, offers_mark_background_service,
    wsl_background_shell_hint_command_for,
};
pub use design_edit::{
    DesignEditHookSpec, DesignEditInput, FileChangeTool, PathStyle, design_edit_command,
    design_edit_deny_text, design_edit_matcher, design_edit_spec,
};
pub use mcp_server::{
    KANGENTIC_MCP_BRIDGE_SCRIPT_ENV, KangenticMcpRelay, KangenticMcpServer, McpServerInput,
    kangentic_mcp_relay, kangentic_mcp_relay_env, kangentic_mcp_server, mcp_bridge_script_env,
    start_run_mcp_relay,
};
pub use node::{HookNode, HookNodeState, LOGIN_SHELL_TIMEOUT, node_path_from_login_shell_output};
pub use plan_approval::{
    PLAN_APPROVAL_MODE, PLAN_APPROVAL_TOOL_INPUT, PlanApprovalHookSpec, PlanToolApprovalHookSpec,
    PlanToolInputJudgedCall, plan_approval_command,
};
pub use workspace_copy::{copy_hook_program_into, copy_program_to};
