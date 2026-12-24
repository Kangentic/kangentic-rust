//! The connector against what `fixtures/record-bitbucket.ts` recorded, over the same scripted network.

use std::sync::Arc;

use kangentic_boards_jira_gitlab_azure::bitbucket::BitbucketAccounts;
use kangentic_git_core::Git;

use super::{BitbucketConnector, BitbucketConnectorParts};
use crate::test_support::play::{World, replay};

pub(crate) async fn connector(world: Arc<World>, git: Git) -> BitbucketConnector {
    BitbucketConnector::new(BitbucketConnectorParts {
        accounts: world
            .signed_in("bitbucket-credentials.json", BitbucketAccounts::new)
            .await,
        git,
        remotes: world.clone(),
        clock: world.clone(),
        reports: world,
    })
}

#[tokio::test]
async fn judges_whether_it_can_merge() {
    replay("bitbucket-readiness", connector).await;
}

#[tokio::test]
async fn finds_a_pull_request() {
    replay("bitbucket-pull-request", connector).await;
}

#[tokio::test]
async fn finds_the_pull_request_of_a_commit() {
    replay("bitbucket-commit", connector).await;
}

#[tokio::test]
async fn tells_what_a_refusal_means() {
    replay("bitbucket-refusals", connector).await;
}

#[tokio::test]
async fn uses_the_sign_in_of_the_server() {
    replay("bitbucket-sign-in", connector).await;
}

#[tokio::test]
async fn reads_checks_and_their_logs() {
    replay("bitbucket-checks", connector).await;
}

#[tokio::test]
async fn creates_a_pull_request() {
    replay("bitbucket-create-pull-request", connector).await;
}

#[tokio::test]
async fn reads_addresses_and_terminal_text() {
    replay("bitbucket-text", connector).await;
}
