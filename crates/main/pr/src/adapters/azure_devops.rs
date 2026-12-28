//! Azure DevOps.

mod connector;
pub mod remote;
#[cfg(test)]
pub(crate) mod tests;

pub use connector::{AzureDevOpsConnector, AzureDevOpsConnectorParts};
