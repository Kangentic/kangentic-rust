//! The connector against what `fixtures/record-gitlab.ts` recorded, over the same scripted network.

use std::sync::Arc;

use kangentic_boards_jira_gitlab_azure::gitlab::GitLabAccounts;
use kangentic_git_core::Git;
use kangentic_port_fixtures::load;

use super::connector::strip_log_line;
use super::{GitLabConnector, GitLabConnectorParts};
use crate::test_support::play::{World, replay};

pub(crate) async fn connector(world: Arc<World>, git: Git) -> GitLabConnector {
    GitLabConnector::new(GitLabConnectorParts {
        accounts: world
            .signed_in("gitlab-credentials.json", GitLabAccounts::new)
            .await,
        git,
        remotes: world.clone(),
        clock: world.clone(),
        reports: world,
    })
}

#[tokio::test]
async fn judges_whether_it_can_merge() {
    replay("gitlab-readiness", connector).await;
}

#[tokio::test]
async fn finds_a_merge_request() {
    replay("gitlab-merge-request", connector).await;
}

#[tokio::test]
async fn tells_who_may_push_to_a_fork() {
    replay("gitlab-fork", connector).await;
}

#[tokio::test]
async fn finds_the_merge_request_of_a_commit() {
    replay("gitlab-commit", connector).await;
}

#[tokio::test]
async fn tells_what_a_refusal_means() {
    replay("gitlab-refusals", connector).await;
}

#[tokio::test]
async fn uses_the_sign_in_of_the_server() {
    replay("gitlab-sign-in", connector).await;
}

#[tokio::test]
async fn reads_checks_and_their_logs() {
    replay("gitlab-checks", connector).await;
}

#[tokio::test]
async fn creates_a_merge_request() {
    replay("gitlab-create-merge-request", connector).await;
}

#[tokio::test]
async fn reads_addresses_and_terminal_text() {
    replay("gitlab-text", connector).await;
}

#[test]
fn shows_a_log_line_as_the_runner_did() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "strip-gitlab-log-line") {
        case.assert_returns(&strip_log_line(&case.argument::<String>(0)));
    }
}
