//! Bitbucket, at bitbucket.org or on a server of the user's own: the open pull requests of a repository.

mod accounts;
mod adapter;
mod client;
mod connection;
mod mapper;
mod oauth;
mod source;
#[cfg(test)]
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../jira/src/testing.rs"]
mod testing;
#[cfg(test)]
mod tests;

// The modules name these as `crate::answer`.
use kangentic_boards_shared::services::{answer, js, service, site_accounts, site_service};

pub use accounts::{
    BitbucketAccounts, BitbucketCredential, BitbucketMethod, bitbucket_accounts, connected_by_host,
};
pub use adapter::BitbucketAdapter;
pub use client::{BitbucketClient, http_error_of};
pub use connection::BitbucketConnection;
pub use source::{BitbucketSource, URL_PARSER, project_key_of};
