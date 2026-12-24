//! GitHub, on github.com or a company's own server.

mod checks;
mod connector;
mod readiness;
pub mod remote;
#[cfg(test)]
mod tests;

pub use connector::{GitHubConnector, GitHubConnectorParts};
