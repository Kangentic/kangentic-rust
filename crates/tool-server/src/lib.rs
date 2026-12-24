//! The tools agents call, with their descriptions and argument rules.
//!
//! One module registers the tools of one kind, with a function `register` that adds them to a [`Toolbox`].
//! A tool finds its project with the [`RequestResolver`] of its request, and does its work through that
//! project's [`CommandContext`].
//!
//! Which tools a caller gets, and the server they are served from, is not decided here: `agent-core` ports
//! `mcp-http-server.ts`.

pub mod answer_searches;
pub mod caller_task;
pub mod caller_url;
pub mod context;
pub mod error;
pub mod handler_helpers;
mod js;
pub mod label_priority_schema;
pub mod project_mention;
pub mod project_resolver;
pub mod reports;
pub mod server_instructions;
pub mod tool_call_logging;
pub mod toolbox;
pub mod workflow_agent_scope;

pub use context::{CallFacts, CommandContext, CommandResponse};
pub use error::ToolError;
pub use project_resolver::{RequestResolver, ResolvedProject};
pub use reports::ToolReports;
pub use toolbox::Toolbox;
