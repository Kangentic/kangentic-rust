//! Jira, at Atlassian or on a server of the user's own: the issues of a board, a project, a filter or a search.

mod accounts;
mod adapter;
mod client;
mod connection;
mod jql;
mod mapper;
mod oauth;
mod site;
mod source;
#[cfg(test)]
#[expect(dead_code, reason = "other crates use more of it")]
mod testing;
#[cfg(test)]
#[path = "../../../shared/src/testing_log.rs"]
mod testing_log;
#[cfg(test)]
mod tests;

// The modules name these as `crate::answer`.
use kangentic_boards_shared::services::{answer, downloads, js, service};

pub use accounts::{JiraAccounts, JiraCredential};
pub use adapter::JiraAdapter;
pub use connection::JiraConnection;
pub use source::URL_PARSER;
