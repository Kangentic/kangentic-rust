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
mod tests;

pub use accounts::{JiraAccounts, JiraCredential};
pub use adapter::JiraAdapter;
pub use connection::JiraConnection;
pub use oauth::IsNetworkFailure;
pub use source::URL_PARSER;
