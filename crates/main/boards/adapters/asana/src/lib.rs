//! Asana, through its REST API: the tasks of a project, with a token the user made.

mod adapter;
mod client;
mod connection;
mod mapper;
mod secret_file;
#[cfg(test)]
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../jira/src/testing.rs"]
mod testing;
#[cfg(test)]
#[path = "../../../shared/src/testing_log.rs"]
mod testing_log;
#[cfg(test)]
mod tests;

// The modules name these as `crate::answer`.
use kangentic_boards_shared::services::{answer, js, service};

pub use adapter::{AsanaAdapter, URL_PARSER};
pub use client::AsanaClient;
pub use connection::AsanaConnection;
