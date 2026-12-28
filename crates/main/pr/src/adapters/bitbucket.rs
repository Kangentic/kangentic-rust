//! Bitbucket Cloud, and Bitbucket Data Center on a company's own server.

mod connector;
pub mod remote;
#[cfg(test)]
pub(crate) mod tests;

pub use connector::{BitbucketConnector, BitbucketConnectorParts};
