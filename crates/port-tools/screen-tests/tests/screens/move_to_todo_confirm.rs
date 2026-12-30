//! The question before a move back to To Do, which takes the work tree, the branch and the conversation away.
//!
//! It comes when the work tree has changes, or when nobody could look.
use crate::expect::expect;
use crate::gestures::click_past_drag_swallow;
use crate::locator::Find;
use crate::one_agent::{OneAgent, TASK};
use crate::page::Page;
use crate::runner::File;

use super::move_to_done_confirm::dragging::{
    TITLE, asked_about, break_checks, card, card_in, pending, press_card, watch_checks,
    with_worktree,
};

pub const FILE: File = File::free(&[
    (
        "Move to To Do - Pending Changes Confirmation > shows confirmation dialog when task has pending changes",
        question,
    ),
    (
        "Move to To Do - Pending Changes Confirmation > cancel keeps task in original column",
        cancel,
    ),
    (
        "Move to To Do - Pending Changes Confirmation > confirm moves task to To Do",
        confirm,
    ),
    (
        "Move to To Do - Pending Changes Confirmation > no confirmation when task has no pending changes",
        no_changes,
    ),
    (
        "Move to To Do - Pending Changes Confirmation > shows warning when git check fails",
        git_failure,
    ),
]);

const QUESTION: &str = "text=Reset task?";

/// A board whose work tree has so many changed files and commits.
#[track_caller]
fn launch_with_changes(files: u32, commits: u32) -> Page {
    OneAgent {
        before: pending(files, commits, None),
        ..with_worktree()
    }
    .launch()
}

#[track_caller]
fn drop_on_to_do(page: &Page) {
    let overlay = page.locator(".drag-overlay").having_text(TITLE);
    let (x, y) = press_card(page, &card(page, TITLE), "To Do", 80.0);
    expect(&overlay).timeout(2_000).to_be_visible();
    page.mouse_move_in(x, y, 30);
    // The column lights up once the drag has found it. A drop before that would go nowhere.
    page.locator(r#"[data-swimlane-name="To Do"].drop-highlight"#)
        .wait_attached(2_000);
    page.mouse_up();
    // Nothing hangs on the answer: whoever clicks next copes with a drag that has not ended.
    let _ = overlay.comes_to_be("detached", 2_000);
}

#[track_caller]
fn expect_question(page: &Page) {
    expect(&page.locator(QUESTION))
        .timeout(3_000)
        .to_be_visible();
}

/// Clicks this button of the question, which goes away then.
#[track_caller]
fn answer(page: &Page, button: &str) {
    let question = page.locator(QUESTION);
    let button = page.locator(&format!(r#"button:has-text("{button}")"#));
    click_past_drag_swallow(&button, &question, "hidden");
    expect(&question).timeout(3_000).to_be_hidden();
}

#[track_caller]
fn expect_in_to_do(page: &Page) {
    expect(&card_in(page, "To Do", TITLE))
        .timeout(5_000)
        .to_be_visible();
}

fn question() {
    let page = launch_with_changes(5, 2);
    watch_checks(&page);
    expect(&card_in(&page, "Executing", TITLE)).to_be_visible();
    drop_on_to_do(&page);
    expect_question(&page);
    // The core needs the task, because another one can have worked in the same folder.
    assert_eq!(asked_about(&page)["taskId"], TASK);
    for part in [
        "text=5 uncommitted files",
        "text=2 unpushed commits",
        r#"button:has-text("Reset")"#,
        r#"button:has-text("Keep Working")"#,
    ] {
        expect(&page.locator(part)).to_be_visible();
    }
}

fn cancel() {
    let page = launch_with_changes(3, 1);
    drop_on_to_do(&page);
    expect_question(&page);
    answer(&page, "Keep Working");
    expect(&card_in(&page, "Executing", TITLE)).to_be_visible();
}

fn confirm() {
    let page = launch_with_changes(3, 1);
    drop_on_to_do(&page);
    expect_question(&page);
    answer(&page, "Reset");
    expect_in_to_do(&page);
}

fn no_changes() {
    let page = with_worktree().launch();
    drop_on_to_do(&page);
    expect(&page.locator(QUESTION))
        .timeout(2_000)
        .to_be_hidden();
    expect_in_to_do(&page);
}

fn git_failure() {
    let page = launch_with_changes(3, 1);
    break_checks(&page);
    drop_on_to_do(&page);
    expect_question(&page);
    expect(&page.locator("text=Unable to verify pending changes")).to_be_visible();
}
