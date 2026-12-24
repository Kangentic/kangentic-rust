//! The connector against what `fixtures/record-azure.ts` recorded, over the same scripted `az`.

use std::sync::Arc;

use kangentic_agent_common::files::SystemFiles;
use kangentic_boards_jira_gitlab_azure::azure_devops::{AzureDevOpsClient, AzureParts};
use kangentic_git_core::Git;
use serde_json::json;

use super::{AzureDevOpsConnector, AzureDevOpsConnectorParts};
use crate::shared::connector::PrConnector as _;
use crate::test_support::play::{World, replay, replay_text};

fn connector(world: &Arc<World>, _git: Git) -> AzureDevOpsConnector {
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
    replay_text("azure-text", connector, |connector, text| {
        let forks = ["Their Project/web", "web", "/web", "a/", "a/b/c"];
        json!(forks.map(|fork| connector.head_repository_url(text, fork)))
    });
}
