//! The HTTP server agents call tools on, and the argument checks for every tool.
//!
//! A tool is declared with [`Definition`], and its arguments with the builders of [`schema`]. A
//! [`ToolHost`] hands each caller its [`Tools`], and [`McpServer::start`] serves them. No tool lives here.
//!
//! What an agent reads is the original's, word for word: the tool list, what is wrong with a call, and
//! every refusal.

mod issue;
mod javascript;
mod protocol;
mod refusal;
pub mod schema;
mod server;
mod session;
mod tool;

pub use issue::Issues;
pub use refusal::Caller;
pub use server::{EarlierServer, McpServer, NetworkConfig, StartError, ToolHost};
pub use tokio_util::sync::CancellationToken;
pub use tool::{
    Access, Content, Definition, DuplicateTool, Next, ResourceLink, Tool, ToolCall, ToolFailure,
    ToolResult, Tools,
};

// The unit tests share the example's tools, which name this crate from the outside.
#[cfg(test)]
extern crate self as kangentic_mcp_server;
#[cfg(test)]
mod comparing;
#[cfg(test)]
#[path = "../examples/test_tools/recorded.rs"]
mod recorded;
#[cfg(test)]
#[path = "../examples/test_tools/tools.rs"]
mod test_tools;
