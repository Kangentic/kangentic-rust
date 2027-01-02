//! Who calls a tool, for which project, and how the answer is written.

pub mod board_changes;
pub mod caller_task;
pub mod caller_url;
pub mod context;
pub mod delete_project;
pub(super) mod forward;
pub mod handler_helpers;
pub mod left_panel;
pub mod owner_deed;
pub mod paths_of_agents;
pub mod project_mention;
pub mod project_resolver;
pub mod register_project;
pub mod tool_call_logging;
pub mod tool_result;
pub mod toolbox;
pub mod workflow_agent_scope;
