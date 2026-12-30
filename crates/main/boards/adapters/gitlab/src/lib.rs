//! GitLab, at gitlab.com or on a server of the user's own: the issues of a project or a group.

mod accounts;
mod adapter;
mod client;
mod connection;
mod instance;
mod mapper;
mod oauth;
mod source;
mod status;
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
use kangentic_boards_shared::services::{
    answer, downloads, js, service, site_accounts, site_service,
};

pub use accounts::{
    GitLabAccounts, GitLabCredential, GitLabMethod, connected_hosts, gitlab_accounts,
    with_known_scopes,
};
pub use adapter::GitLabAdapter;
pub use client::{GitLabClient, http_error_of};
pub use connection::GitLabConnection;
pub use source::URL_PARSER;
