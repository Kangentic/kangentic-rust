//! Deleting many finished tasks when it does not go well. Without these a user does not learn which worktrees were left behind, or
//! sees tasks as gone that were never deleted.
use crate::app::{launch_seeded, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Bulk delete - partial failure + hard failure UI behavior > shows partial-failure error toast when some worktrees could not be removed",
        some_worktrees_remain,
    ),
    (
        "Bulk delete - partial failure + hard failure UI behavior > shows (N failed) red fragment inside progress pill when failures are emitted mid-flight",
        failures_in_the_progress,
    ),
    (
        "Bulk delete - partial failure + hard failure UI behavior > BulkToolbar is hidden during bulk delete and reappears when complete",
        toolbar_is_hidden,
    ),
    (
        "Bulk delete - partial failure + hard failure UI behavior > reverts optimistic task removal and shows error toast when IPC throws",
        refused_delete,
    ),
    (
        "Bulk delete - partial failure + hard failure UI behavior > unsubscribes progress listener in finally even when IPC throws",
        late_report,
    ),
]);

/// How many finished tasks the seed has.
const TASKS: usize = 5;
/// Why the core refuses a delete here.
const REFUSAL: &str = "No project is currently open";

/// The dialog with the finished tasks.
#[track_caller]
fn open() -> Page {
    let page = launch_seeded(include_str!("seeds/bulk_delete_failures.js"));
    page.locator(r#"[data-swimlane-name="Done"]"#)
        .wait_visible(15_000);
    page.get_by_test_id("view-all-completed").click();
    page.get_by_test_id("completed-tasks-dialog")
        .wait_visible(5_000);
    poll(|| rows(&page).count()).to_be(TASKS);
    page
}

fn rows(page: &Page) -> Locator {
    page.get_by_test_id("completed-task-row")
}

fn progress(page: &Page) -> Locator {
    page.get_by_test_id("bulk-delete-progress")
}

fn delete_button(page: &Page) -> Locator {
    page.get_by_test_id("bulk-delete-btn")
}

/// The notice with these words.
fn toast(page: &Page, words: &str) -> Locator {
    page.get_by_test_id("toast").having_text(words)
}

#[track_caller]
fn select_all(page: &Page) {
    page.get_by_test_id("select-all-checkbox").check();
}

/// Two of the worktrees cannot be removed by the next delete.
#[track_caller]
fn fail_two(page: &Page) {
    page.evaluate(
        "() => { window.__mockBulkDeleteFailureIds = ['archived-fail-0', 'archived-fail-1']; }",
    );
}

/// Holds the answer of the next delete, so that the page can be looked at while it runs. With a reason the delete then fails with
/// it. Without one the mock does its work, reports its progress and only answers late.
#[track_caller]
fn hold_delete(page: &Page, reason: Option<&str>) {
    page.evaluate_with(
        "(reason) => {
          const { tasks } = window.electronAPI;
          const original = tasks.bulkDelete;
          window.__bulkDelete = (ids) => original(ids);
          tasks.bulkDelete = async (ids, projectId) => {
            const answered = new Promise((resolve) => { window.__releaseBulkDelete = resolve; });
            if (reason) {
              await answered;
              throw new Error(reason);
            }
            const result = await original(ids, projectId);
            await answered;
            return result;
          };
        }",
        reason,
    );
}

#[track_caller]
fn release_delete(page: &Page) {
    page.evaluate("() => window.__releaseBulkDelete()");
}

fn some_worktrees_remain() {
    let page = open();
    select_all(&page);
    fail_two(&page);
    delete_button(&page).click();

    let is_over = || {
        page.evaluate("() => window.__zustandStores.board.getState().bulkDeleteProgress === null")
    };
    poll(is_over).timeout(8_000).to_be(true);

    // It counts against all tasks, because the row of each one is gone.
    let toast = toast(&page, "Some worktrees remain");
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-body"))
        .to_have_text("2 of 5 worktrees could not be cleaned up.");
}

fn failures_in_the_progress() {
    let page = open();
    select_all(&page);
    fail_two(&page);
    hold_delete(&page, None);
    delete_button(&page).click();

    let failed = progress(&page).get_by_text("(2 failed)");
    expect(&failed).to_be_visible();
    expect(&failed).to_have_class(pattern("text-red-400", ""));

    release_delete(&page);
    expect(&progress(&page)).to_have_count(0);
}

fn toolbar_is_hidden() {
    let page = open();
    let checkbox = |place| rows(&page).nth(place).get_by_role(&Role::of("checkbox"));
    checkbox(0).check();
    checkbox(1).check();
    let delete = delete_button(&page);
    expect(&delete).to_be_visible();

    hold_delete(&page, None);
    delete.click();
    expect(&progress(&page)).to_be_visible();
    expect(&delete).to_have_count(0);

    // A row picked while the delete runs brings no toolbar until the progress is gone.
    expect(&rows(&page)).to_have_count(TASKS - 2);
    let remaining = checkbox(0);
    remaining.check();
    settle_frames(&page, 2);
    expect(&delete).to_have_count(0);

    release_delete(&page);
    expect(&progress(&page)).to_have_count(0);
    expect(&delete).to_be_visible();

    // That row was all that was selected, because the deleted ones are no longer.
    remaining.uncheck();
    expect(&delete).to_have_count(0);
}

fn refused_delete() {
    let page = open();
    select_all(&page);
    hold_delete(&page, Some(REFUSAL));
    delete_button(&page).click();

    // The rows leave at once, and come back when the delete is refused.
    expect(&rows(&page)).to_have_count(0);
    release_delete(&page);
    expect(&rows(&page)).to_have_count(TASKS);

    let toast = toast(&page, "Couldn't delete tasks");
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-body")).to_have_text("No project is currently open.");
}

fn late_report() {
    let page = open();
    select_all(&page);
    hold_delete(&page, Some(REFUSAL));
    delete_button(&page).click();
    expect(&rows(&page)).to_have_count(0);
    release_delete(&page);
    expect(&toast(&page, "Couldn't delete tasks")).to_be_visible();
    expect(&progress(&page)).to_have_count(0);

    // A report that comes late, from a delete of no real task. A listener left behind would draw it.
    page.evaluate("() => window.__bulkDelete(['no-such-task'])");
    settle_frames(&page, 2);
    expect(&progress(&page)).to_have_count(0);
}
