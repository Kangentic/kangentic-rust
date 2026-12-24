//! GitLab, on gitlab.com or a company's own server.

mod connector;
pub mod remote;
#[cfg(test)]
mod tests;

pub use connector::{GitLabConnector, GitLabConnectorParts};
