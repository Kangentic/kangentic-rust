//! The question before a move to Done, which takes the work tree away.
//!
//! It comes only when the work tree has changes, or when nobody could look. Without changes, and without a work tree, the card just
//! goes to Done.
use serde_json::{Value, json};

use crate::expect::{expect, poll};
use crate::gestures::click_past_drag_swallow;
use crate::locator::Find;
use crate::one_agent::{OneAgent, TASK};
use crate::page::Page;
use crate::runner::File;

pub mod dragging;

use dragging::{
    BRANCH, TITLE, asked_about, board_says, break_checks, card_in, drop_on_done, expect_in_done,
    flying, is_archived, lane, one_card, pending, watch_checks, with_worktree,
};

pub const FILE: File = File::free(&[
    (
        "Move to Done - Delete Worktree Confirmation > shows confirmation dialog when dropping a task on Done with pending changes",
        question,
    ),
    (
        "Move to Done - Delete Worktree Confirmation > cancel restores the task to its original column",
        cancel,
    ),
    (
        "Move to Done - Delete Worktree Confirmation > pending unpushed commits force the dialog",
        unpushed_commits,
    ),
    (
        "Move to Done - Delete Worktree Confirmation > git failure forces the dialog with the fallback warning copy",
        git_failure,
    ),
    (
        "Move to Done - Delete Worktree Confirmation > requestDoneConfirmDirect with pending changes shows danger dialog",
        without_flight,
    ),
    (
        "Move to Done - Delete Worktree Confirmation > the probe always fires for worktree tasks",
        check_is_asked,
    ),
    (
        "Move to Done - Delete Worktree Confirmation > no dialog when the task has no worktree to delete",
        no_worktree,
    ),
    (
        "Move to Done - Delete Worktree Confirmation > names the worktree live branch over the stored slug",
        live_branch,
    ),
]);

const QUESTION: &str = "text=Move to Done?";

#[track_caller]
fn launch(board: &OneAgent) -> Page {
    let page = board.launch();
    lane(&page, "Done").wait_visible(15_000);
    page
}

/// A board whose work tree has so many changed files and commits, and this branch.
#[track_caller]
fn launch_with_changes(files: u32, commits: u32, branch: Option<&str>) -> Page {
    launch(&OneAgent {
        before: pending(files, commits, branch),
        ..with_worktree()
    })
}

#[track_caller]
fn expect_question(page: &Page) {
    expect(&page.locator(QUESTION))
        .timeout(3_000)
        .to_be_visible();
}

fn question() {
    let page = launch_with_changes(1, 0, None);
    expect(&card_in(&page, "Executing", TITLE)).to_be_visible();
    drop_on_done(&page, TITLE);
    expect_question(&page);

    // The work tree goes, and the branch and the conversation stay.
    let says = |words: &str| {
        expect(&page.locator(&format!("text={words}"))).to_be_visible();
    };
    says("Local worktree will be deleted");
    expect(&page.locator(r#"[data-testid="done-confirm-branch-fate"]"#))
        .to_contain_text("will be kept");
    says(BRANCH);
    says("Session history will be kept");
    says("the worktree will be recreated from the branch's last commit");
    expect(&page.locator(r#"button:has-text("Move")"#).first()).to_be_visible();
    expect(&page.locator(r#"button:has-text("Cancel")"#)).to_be_visible();
}

fn cancel() {
    let page = launch_with_changes(1, 0, None);
    drop_on_done(&page, TITLE);
    expect_question(&page);
    let question = page.locator(QUESTION);
    click_past_drag_swallow(
        &page.locator(r#"button:has-text("Cancel")"#),
        &question,
        "hidden",
    );
    expect(&question).timeout(3_000).to_be_hidden();

    expect(&card_in(&page, "Executing", TITLE)).to_be_visible();
    expect(&flying(&page)).to_have_count(0);
    assert_eq!(board_says(&page, "state.completingTask === null"), true);
    assert_eq!(board_says(&page, "state.completingTaskIds.size"), 0);
    assert!(!is_archived(&page));
}

fn unpushed_commits() {
    let page = launch_with_changes(0, 2, None);
    drop_on_done(&page, TITLE);
    expect_question(&page);
    expect(&page.locator(r#"[data-testid="done-confirm-unpushed"]"#))
        .to_have_text("2 unpushed commits");
    // The branch keeps them, so nothing may say that they are lost.
    expect(&page.locator(r#"[data-testid="done-confirm-branch-fate"]"#))
        .to_contain_text("will be kept");
    expect(&page.locator("text=will be lost")).to_have_count(0);
}

/// Nobody knows then what is in the work tree, so it must not go without a question.
fn git_failure() {
    let page = launch(&with_worktree());
    break_checks(&page);
    drop_on_done(&page, TITLE);
    expect_question(&page);
    expect(&page.locator("text=Unable to verify pending changes")).to_be_visible();
}

/// When the place of the card got lost during a drag, nothing can fly, and the board asks right away.
fn without_flight() {
    let page = launch(&with_worktree());
    page.evaluate_with(
        "(id) => {
          const state = window.__zustandStores.board.getState();
          const task = state.tasks.find((one) => one.id === id);
          const done = state.swimlanes.find((lane) => lane.role === 'done');
          state.requestDoneConfirmDirect(
            { id, title: task.title, branch_name: task.branch_name, worktree_path: task.worktree_path },
            { taskId: id, targetSwimlaneId: done.id, targetPosition: 0 },
            { hasPendingChanges: true, uncommittedFileCount: 2, unpushedCommitCount: 1, currentBranch: null },
          );
        }",
        TASK,
    );
    expect_question(&page);
    expect(&page.locator("text=2 uncommitted files will be lost")).to_be_visible();
    expect(&page.locator(r#"[data-testid="done-confirm-unpushed"]"#))
        .to_have_text("1 unpushed commit");
}

/// The core gets all it needs to tell whose commits are in the work tree: the pull request with its address, because another
/// repository can have one of the same number, and the last commits of it.
fn check_is_asked() {
    let url = "https://github.com/other-org/other-repo/pull/42";
    let (head, local_head) = ("a".repeat(40), "b".repeat(40));
    let page = launch(&OneAgent {
        after: "window.__mockPreConfigure((state) => {
          state.projectConfigs[state.projects[0].path] = { git: { autoCleanup: false } };
        });"
        .to_owned(),
        ..one_card(json!({
            "worktree_path": "/mock/worktrees/one", "branch_name": BRANCH, "pr_number": 42, "pr_url": url,
            "pr_head_sha": head, "pr_head_local_sha": local_head,
        }))
    });
    watch_checks(&page);
    drop_on_done(&page, TITLE);

    expect_in_done(&page, &[TITLE]);
    expect(&page.locator(QUESTION)).to_have_count(0);
    poll(|| asked_about(&page).is_object())
        .timeout(2_000)
        .to_be(true);
    let asked = asked_about(&page);
    let names = ["taskId", "autoCleanup", "prNumber", "prUrl", "prHeadShas"];
    assert_eq!(
        json!(names.map(|name| &asked[name])),
        json!([TASK, false, 42, url, [head, local_head]])
    );
}

fn no_worktree() {
    let page = launch(&one_card(Value::Null));
    drop_on_done(&page, TITLE);
    expect_in_done(&page, &[TITLE]);
    expect(&page.locator(QUESTION)).to_have_count(0);
}

/// An agent can give the branch another name. The question has to name the one that is there.
fn live_branch() {
    let page = launch_with_changes(1, 0, Some("agent-renamed-branch"));
    drop_on_done(&page, TITLE);
    expect_question(&page);
    expect(&page.locator("text=agent-renamed-branch")).to_be_visible();
    expect(&page.locator(&format!("text={BRANCH}"))).to_have_count(0);
}
