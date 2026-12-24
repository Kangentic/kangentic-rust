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
mod tests;

pub use accounts::{GitLabAccounts, GitLabCredential, GitLabMethod};
pub use adapter::GitLabAdapter;
pub use client::{GitLabClient, http_error_of};
pub use connection::GitLabConnection;
pub use source::URL_PARSER;
