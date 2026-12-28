//! Bitbucket, at bitbucket.org or on a server of the user's own: the open pull requests of a repository.

mod accounts;
mod adapter;
mod client;
mod connection;
mod mapper;
mod oauth;
mod source;
#[cfg(test)]
mod tests;

pub use accounts::{BitbucketAccounts, BitbucketCredential, BitbucketMethod};
pub use adapter::BitbucketAdapter;
pub use client::{BitbucketClient, http_error_of};
pub use connection::BitbucketConnection;
pub use source::{BitbucketSource, URL_PARSER, project_key_of};
