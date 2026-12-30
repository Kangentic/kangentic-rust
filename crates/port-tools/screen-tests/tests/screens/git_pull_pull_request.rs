//! A task whose pull request comes from a fork: its menu offers Pull when nothing is left to commit, and Push when the owner of the
//! fork allows it. A pull that failed says why.
use serde_json::{Value, json};

use super::git_actions_dialogs::{GitTask, open_menu, open_task, put};
use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "the menu turns Pull off with uncommitted changes and Push off for a fork that allows no edits",
        both_off,
    ),
    (
        "a failed pull toasts \"Couldn't pull\" with the host's reason",
        failed_pull,
    ),
]);

/// A task without a running agent, with its menu open.
#[track_caller]
fn open(work_state: Value) -> (Page, Locator) {
    let page = GitTask {
        work_state,
        task: json!({
            "pr_number": 5,
            "pr_url": "https://github.com/example/repo/pull/5",
            "pr_state": "open",
            "pr_merge_readiness": "pending",
            "pr_head_sha": "a".repeat(40),
            "pr_head_branch": "contrib",
            "pr_head_repository": "contributor/repo",
            "pr_maintainer_can_push": 0,
            "pr_head_local_sha": null,
        }),
        session: json!({ "status": "exited" }),
        ..GitTask::default()
    }
    .launch();
    let menu = open_menu(&open_task(&page));
    (page, menu)
}

fn both_off() {
    let (_page, menu) = open(json!({
        "pushTarget": "contrib",
        "pushRepository": "contributor/repo",
        "canCreatePullRequest": false,
        "pullRequestAhead": true,
        "uncommittedFileCount": 2,
        "unpushedCommitCount": 1,
        "pushBlockedBy": "contributor",
    }));
    let pull = menu.get_by_test_id("kebab-git-pull-pull-request");
    expect(&pull).to_be_disabled();
    expect(&pull).to_have_accessible_description("Commit or discard the changes first");

    let push = menu.get_by_test_id("kebab-git-push");
    expect(&push).to_be_disabled();
    expect(&push).to_have_accessible_description("contributor does not allow edits by maintainers");
}

fn failed_pull() {
    let (page, menu) = open(json!({
        "pushTarget": "contrib",
        "pushRepository": "contributor/repo",
        "canCreatePullRequest": false,
        "pullRequestAhead": true,
    }));
    put(
        &page,
        &json!({ "__mockGitActionResult": {
            "outcome": "failed",
            "step": "pull",
            "message": "The branch has diverged",
        } }),
    );
    let pull = menu.get_by_test_id("kebab-git-pull-pull-request");
    expect(&pull).to_be_enabled();
    pull.click();
    let toast = page.get_by_test_id("toast").having_text("Couldn't pull");
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Couldn't pull");
    expect(&toast.get_by_test_id("toast-body")).to_contain_text("The branch has diverged");
}
