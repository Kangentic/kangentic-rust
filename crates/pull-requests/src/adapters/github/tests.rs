//! The connector against what `fixtures/record-github.ts` recorded, over the same scripted `gh` and git.

use std::sync::Arc;

use kangentic_agent_common::files::SystemFiles;
use kangentic_boards_github_linear::github::{GitHubClient, GitHubParts};
use kangentic_git_core::Git;
use serde_json::json;

use super::{GitHubConnector, GitHubConnectorParts};
use crate::shared::connector::PrConnector as _;
use crate::test_support::play::{World, replay, replay_text};

fn connector(world: &Arc<World>, git: Git) -> GitHubConnector {
    let client = GitHubClient::new(GitHubParts {
        commands: world.clone(),
        http: world.clone(),
        clock: world.clone(),
        reports: world.clone(),
    });
    GitHubConnector::new(GitHubConnectorParts {
        client: Arc::new(client),
        git,
        remotes: world.clone(),
        clock: world.clone(),
        files: Arc::new(SystemFiles),
        temp_directory: world.temp_directory(),
    })
}

#[tokio::test]
async fn judges_whether_it_can_merge() {
    replay("github-readiness", connector).await;
}

#[tokio::test]
async fn reads_who_may_pass_a_ruleset_and_remembers_it() {
    replay("github-ruleset-bypass", connector).await;
}

#[tokio::test]
async fn finds_a_pull_request() {
    replay("github-pull-request", connector).await;
}

#[tokio::test]
async fn finds_the_pull_request_of_a_commit() {
    replay("github-commit", connector).await;
}

#[tokio::test]
async fn reads_checks_and_their_logs() {
    replay("github-checks", connector).await;
}

#[tokio::test]
async fn creates_a_pull_request() {
    replay("github-create-pull-request", connector).await;
}

#[tokio::test]
async fn reads_addresses_and_terminal_text() {
    replay_text("github-text", connector, |connector, text| {
        json!(connector.head_repository_url(text, "fork/web"))
    });
}
