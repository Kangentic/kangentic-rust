//! Azure DevOps.

mod connector;
pub mod remote;
#[cfg(test)]
mod tests;

pub use connector::{AzureDevOpsConnector, AzureDevOpsConnectorParts};
