//! The board loads only the newest finished tasks, and all of them when somebody looks at the whole list. Without this a long history
//! slows each start, the count is wrong, or an old finished task cannot be opened.
use crate::app::launch_seeded;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "archive lazy-load > board hydrates the preview, not the full archive",
        board_has_the_newest,
    ),
    (
        "archive lazy-load > opening the Completed dialog loads the full archive exactly once",
        dialog_loads_all,
    ),
    (
        "archive lazy-load > a full load that fails stops the spinner and leaves the preview rows",
        failed_load,
    ),
    (
        "archive lazy-load > agent-driven reload with the dialog open does not shrink the full list",
        reload_with_dialog,
    ),
    (
        "archive lazy-load > closing the dialog downgrades back to the preview on the next reload",
        reload_after_dialog,
    ),
    (
        "archive lazy-load > opening a finished task older than the preview loads it and opens its window",
        old_task,
    ),
]);

/// How many finished tasks the seed has.
const ALL: usize = 20;
/// How many of them the board loads.
const NEWEST: usize = 15;
const LOAD_ALL: &str = "tasks.listArchived";
const LOAD_NEWEST: &str = "tasks.listArchivedPreview";

#[track_caller]
fn open() -> Page {
    let page = launch_seeded(include_str!("seeds/archived_lazy_load.js"));
    page.wait_for_selector(r#"[data-swimlane-name="Done"]"#, 15_000);
    page
}

/// How often the page has asked the core for this since the counts were reset.
#[track_caller]
fn asked(page: &Page, message: &str) -> u64 {
    page.read(
        "(message) => window.__getIpcCallCounts()[message] ?? 0",
        message,
    )
}

#[track_caller]
fn reset_counts(page: &Page) {
    page.evaluate("() => { window.__resetIpcCallCounts(); }");
}

/// Clicks on the button above the finished tasks, and gives back the list that opens.
#[track_caller]
fn click_view_all(page: &Page) -> Locator {
    page.get_by_test_id("expand-completed-btn").click();
    page.get_by_test_id("completed-tasks-dialog")
}

/// The line under the list. It counts the rows that are loaded, drawn or not.
fn row_count(dialog: &Locator, count: usize) -> Locator {
    dialog.get_by_text(format!("{count} tasks"))
}

/// Opens the list, and waits until it has all of them.
#[track_caller]
fn open_full_list(page: &Page) -> Locator {
    let dialog = click_view_all(page);
    expect(&dialog).to_be_visible();
    expect(&row_count(&dialog, ALL)).to_be_visible();
    dialog
}

/// An agent has changed a task of this project. The board loads again a moment later.
#[track_caller]
fn tell_of_a_change(page: &Page) {
    page.evaluate(
        "() => {
          window.__mockFireTaskUpdatedByAgent('arch-0', 'Archived Task 0', 'proj-archived-lazy-load');
        }",
    );
}

fn board_has_the_newest() {
    let page = open();
    let done = page.locator(r#"[data-swimlane-name="Done"]"#);
    expect(&done.get_by_text(format!("Completed ({ALL})"))).to_be_visible();
    expect(&done.get_by_test_id("compact-title")).to_have_count(NEWEST);
    assert!(
        asked(&page, LOAD_NEWEST) > 0,
        "the board did not ask for the newest"
    );
    assert_eq!(asked(&page, LOAD_ALL), 0, "the board asked for all of them");
}

fn dialog_loads_all() {
    let page = open();
    reset_counts(&page);
    let dialog = click_view_all(&page);
    expect(&dialog).to_be_visible();
    expect(&dialog.get_by_text(format!("Completed Tasks ({ALL})"))).to_be_visible();
    expect(&row_count(&dialog, ALL)).to_be_visible();
    poll(|| asked(&page, LOAD_ALL)).to_be(1_u64);
}

fn failed_load() {
    let page = open();
    page.evaluate(
        "() => {
          window.electronAPI.tasks.listArchived = () => new Promise((_resolve, reject) => {
            window.__failArchive = () => reject(new Error('database is locked'));
          });
        }",
    );
    let dialog = click_view_all(&page);
    let spinner = dialog.get_by_test_id("archive-loading");
    expect(&spinner).to_be_visible();

    page.evaluate("() => { window.__failArchive(); }");
    expect(&spinner).to_have_count(0);
    expect(&dialog.get_by_text_exactly("Archived Task 0")).to_be_visible();
}

fn reload_with_dialog() {
    let page = open();
    let dialog = open_full_list(&page);
    // With another name for a task, the list after the reload can be told from the one before it.
    page.evaluate(
        "async () => {
          await window.electronAPI.tasks.update({ id: 'arch-0', title: 'Renamed by an agent' });
        }",
    );
    tell_of_a_change(&page);
    expect(&dialog.get_by_text("Renamed by an agent")).to_be_visible();

    expect(&row_count(&dialog, ALL)).to_be_visible();
    expect(&row_count(&dialog, NEWEST)).to_have_count(0);
}

fn reload_after_dialog() {
    let page = open();
    let dialog = open_full_list(&page);
    page.press("Escape");
    expect(&dialog).to_be_hidden();
    reset_counts(&page);

    tell_of_a_change(&page);
    poll(|| asked(&page, LOAD_NEWEST)).until(|count| *count > 0);
    assert_eq!(asked(&page, LOAD_ALL), 0, "nobody looks at all of them now");
}

/// The search and the knowledge graph open a task by its id. The oldest one is not among those the board has loaded, and once
/// nothing opened at all.
fn old_task() {
    let page = open();
    page.evaluate(
        "() => { window.__zustandStores.session.getState().setDetailTaskId('arch-19'); }",
    );
    let window = page.get_by_test_id("task-detail-dialog");
    expect(&window).to_be_visible();
    expect(&window).to_contain_text("Archived Task 19");
    assert!(
        asked(&page, LOAD_ALL) > 0,
        "the window opened without a question for all of them"
    );
}
