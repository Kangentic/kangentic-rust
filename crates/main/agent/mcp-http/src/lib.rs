//! The tools agents call, with their descriptions and argument rules.
//!
//! One module registers the tools of one kind, with a function `register` that adds them to a [`Toolbox`].
//! A tool finds its project with the [`RequestResolver`] of its request, and does its work through that
//! project's [`CommandContext`].
//!
//! Which tools a caller gets, and the server they are served from, is not decided here: `agent-core` ports
//! `mcp-http-server.ts`.

pub mod agent_sessions;
pub mod answer_searches;
pub mod artifact_tools;
pub mod automation_tools;
pub mod background_shell_tools;
mod blocking;
pub mod browser_capture_file;
pub mod browser_tools;
pub mod caller_task;
pub mod caller_url;
pub mod context;
pub mod diagnostics_tools;
pub mod error;
mod forward;
pub mod handler_helpers;
mod js;
pub mod label_priority_schema;
pub mod paths_of_agents;
pub mod profile_tools;
pub mod project_mention;
pub mod project_resolver;
pub mod project_tools;
pub mod prompt_tools;
pub mod register_project;
pub mod reports;
pub mod search_tools;
pub mod server_instructions;
pub mod session_send;
pub mod session_tools;
pub mod shell_pane_tools;
pub mod spawn_override_validation;
pub mod steering_tools;
pub mod task_tools;
pub mod tool_call_logging;
pub mod tool_result;
pub mod toolbox;
pub mod turn_wait;
pub mod turn_wait_tools;
pub mod usage_tools;
pub mod workflow_agent_scope;
pub mod workflow_tools;

pub use context::{CallFacts, CommandContext, CommandResponse};
pub use error::ToolError;
pub use project_resolver::{RequestResolver, ResolvedProject};
pub use reports::ToolReports;
pub use toolbox::Toolbox;
