//! The row above the Changes panel. Without these a user does not see on which branch a task works or how far it is from its base, or
//! sees the branch, the last commit or the pull request twice.
use serde_json::{Value, json};

use crate::app::{fill, launch_seeded};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Changes panel: branch header > shows branch name and ahead/behind in the shared surface header, and no last commit",
        branch_and_distance,
    ),
    (
        "Changes panel: linked PR > a linked PR shows once, as the rail's Pull request section, and never as a pill in the Changes header",
        linked_pull_request,
    ),
]);

/// The app with one task in Code Review, whose Changes panel is open. `task` is what the seed's task has in place of its own values.
#[track_caller]
fn open_changes(summary: &Value, diff: &Value, task: &Value) -> Page {
    let seed = fill(
        include_str!("seeds/changes_panel_branch_header.js"),
        &[
            ("SUMMARY", &summary.to_string()),
            ("DIFF", &diff.to_string()),
            ("TASK", &task.to_string()),
        ],
    );
    let page = launch_seeded(&seed);
    let column = page.locator(r#"[data-swimlane-name="Code Review"]"#);
    column.wait_visible(10_000);
    column.locator("text=Branch Header Task").first().click();
    dialog(&page).wait_visible(8_000);
    if !file_tree(&page).is_visible() {
        page.get_by_test_id("changes-toggle").click();
    }
    // In a task's window the branch stands in this row, and not in the file list.
    header(&page).wait_visible(8_000);
    page
}

#[track_caller]
fn close_changes(page: &Page) {
    page.get_by_test_id("changes-toggle").click();
    page.press("Control+Shift+W");
    expect(&dialog(page)).not().timeout(8_000).to_be_visible();
}

fn dialog(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

fn file_tree(page: &Page) -> Locator {
    page.get_by_test_id("changes-file-tree")
}

fn header(page: &Page) -> Locator {
    page.get_by_test_id("surface-header-changes")
}

fn branch_and_distance() {
    let page = open_changes(
        &json!({
            "currentBranch": "feature/enhance-changes",
            "ahead": 3,
            "behind": 1,
            "lastCommit": { "hash": "abc1234", "subject": "wire branch summary into header" },
        }),
        &json!({
            "files": [{
                "path": "src/index.ts", "status": "M", "insertions": 4, "deletions": 2,
                "original": "old", "modified": "new", "language": "typescript",
            }],
            "totalInsertions": 4,
            "totalDeletions": 2,
        }),
        &json!({ "branch_name": "feature/enhance-changes" }),
    );
    let header = header(&page);

    expect(&header.get_by_test_id("changes-branch-name"))
        .timeout(8_000)
        .to_have_text("feature/enhance-changes");
    // The file list does not say it once more.
    expect(&page.get_by_test_id("changes-branch-name")).to_have_count(1);

    // 3 up, 1 down.
    expect(&header.get_by_test_id("changes-ahead-behind"))
        .timeout(3_000)
        .to_have_text(pattern(r"3\s*1", ""));
    // The task has a worktree of its own, so the row names no project folder.
    expect(&page.get_by_test_id("changes-project-folder")).to_have_count(0);

    // The core sent a last commit, and History below lists it already.
    expect(&page.get_by_test_id("changes-last-commit")).to_have_count(0);
    expect(&header)
        .not()
        .to_contain_text("wire branch summary into header");

    // The file list has no branch to make room for, so it keeps its usual width.
    poll(|| file_tree(&page).bounding_box().width).until(|width| *width < 240.0);

    // This task has no pull request.
    expect(&page.get_by_test_id("changes-pr-section")).to_have_count(0);

    close_changes(&page);
}

fn linked_pull_request() {
    let page = open_changes(
        &json!({
            "currentBranch": "feature/pr-chip",
            "ahead": 1,
            "behind": 0,
            "lastCommit": { "hash": "def5678", "subject": "chip fixture commit" },
        }),
        &Value::Null,
        &json!({
            "branch_name": "feature/pr-chip",
            "pr_number": 77,
            "pr_url": "https://github.com/example/example/pull/77",
            "pr_state": "open",
        }),
    );
    let header = header(&page);

    // The branch is there, so a pill that is missing now is not only late.
    expect(&header.get_by_test_id("changes-branch-name"))
        .timeout(8_000)
        .to_have_text("feature/pr-chip");
    expect(&page.get_by_test_id("changes-pr-section")).to_have_count(1);
    expect(&page.get_by_test_id("changes-pr-open")).to_be_visible();
    // Whatever shows a pull request has this attribute, so a pill with any test id is found.
    expect(&header.locator("[data-pr-state]")).to_have_count(0);

    close_changes(&page);
}
