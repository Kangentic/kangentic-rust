//! The tools agents call, with their descriptions and argument rules.
//!
//! One module registers the tools of one kind, with a function `register` that adds them to a [`Toolbox`].
//! A tool finds its project with the [`RequestResolver`] of its request, and does its work through that
//! project's [`CommandContext`].
//!
//! Which tools a caller gets, and the server they are served from, is not decided here: `agent-core` ports
//! `mcp-http-server.ts`.

mod blocking;
pub mod error;
mod js;
pub mod reports;
pub mod request;
pub mod server_instructions;
pub mod tools;

pub use error::ToolError;
pub use reports::ToolReports;
pub use request::context::{CallFacts, CommandContext, CommandResponse};
pub use request::project_resolver::{RequestResolver, ResolvedProject};
pub use request::toolbox::Toolbox;
