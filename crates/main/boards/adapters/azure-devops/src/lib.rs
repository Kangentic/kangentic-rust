//! Azure DevOps, through its `az` program: the work items of a project or a sprint, and pull requests.

mod adapter;
mod client;
mod failures;
mod pull_requests;
#[cfg(test)]
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../jira/src/testing.rs"]
mod testing;
#[cfg(test)]
#[path = "../../../shared/src/testing_log.rs"]
mod testing_log;
#[cfg(test)]
mod tests;
mod wiql;

// The modules name these as `crate::answer`.
#[cfg(test)]
use kangentic_boards_shared::services::service;
use kangentic_boards_shared::services::{answer, downloads, js};

pub use adapter::{AzureDevOpsAdapter, URL_PARSER};
pub use client::{AzureDevOpsClient, AzureParts};
pub use failures::{AzureCreateError, azure_server_code};
pub use pull_requests::{
    AzureFailedBuildStep, AzureForkRepository, AzurePolicyEvaluation, AzurePrItem,
};
