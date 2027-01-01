//! The connector against what `fixtures/record-azure.ts` recorded, over the same scripted `az`.

use std::sync::Arc;

use kangentic_agent_common::files::SystemFiles;
use kangentic_boards_azure_devops::{AzureDevOpsClient, AzureParts};
use kangentic_git_core::Git;

use super::{AzureDevOpsConnector, AzureDevOpsConnectorParts};
use crate::test_support::play::{World, replay};

pub(crate) async fn connector(world: Arc<World>, _git: Git) -> AzureDevOpsConnector {
    let client = AzureDevOpsClient::new(AzureParts {
        commands: world.clone(),
        http: world.clone(),
        clock: world.clone(),
        reports: world.clone(),
    });
    AzureDevOpsConnector::new(AzureDevOpsConnectorParts {
        client: Arc::new(client),
        remotes: world.clone(),
        files: Arc::new(SystemFiles),
        temp_directory: world.temp_directory(),
    })
}

#[tokio::test]
async fn judges_whether_it_can_merge() {
    replay("azure-readiness", connector).await;
}

#[tokio::test]
async fn finds_a_pull_request() {
    replay("azure-pull-request", connector).await;
}

#[tokio::test]
async fn reads_checks_and_their_logs() {
    replay("azure-checks", connector).await;
}

#[tokio::test]
async fn creates_a_pull_request() {
    replay("azure-create-pull-request", connector).await;
}

#[tokio::test]
async fn reads_addresses_and_terminal_text() {
    replay("azure-text", connector).await;
}

/// `pr-unreadable-cli-output.test.ts` at 62d359c82: a failure that passes, so the task keeps its link.
#[tokio::test]
async fn an_answer_with_nothing_in_it_is_to_be_asked_again() {
    replay("newer/azure-empty-answers", connector).await;
}
