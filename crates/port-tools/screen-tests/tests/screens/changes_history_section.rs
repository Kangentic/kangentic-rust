//! The commits below the files of the Changes panel. Without these their number is wrong while they are folded away, or the user has to
//! fold them anew for each task.
use serde_json::Value;

use crate::app::launch_seeded;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;
use crate::terminal::open_command_terminal;

pub const FILE: File = File::free(&[
    (
        "Changes rail: History section > closed by default with a live count; opening it is remembered across tasks and dialog reopens",
        remembered_for_all_tasks,
    ),
    (
        "Changes rail: History section > a blob carrying the retired per-task collapse follows the remembered choice instead",
        old_choice_of_a_task,
    ),
    (
        "Changes rail: History section > the command-terminal Changes embed (no task) renders no History section",
        none_in_the_terminal,
    ),
]);

#[track_caller]
fn open() -> Page {
    // The page loads the editor for the first time here, and that can take long.
    set_timeout(30_000);
    let page = launch_seeded(include_str!("seeds/changes_history_section.js"));
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .wait_visible(10_000);
    page
}

fn dialog(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

/// The head of the section, which opens and closes it.
fn history(page: &Page) -> Locator {
    page.get_by_test_id("changes-history-toggle")
}

#[track_caller]
fn open_task(page: &Page, title: &str) {
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator(&format!("text={title}"))
        .first()
        .click();
    dialog(page).wait_visible(8_000);
}

#[track_caller]
fn close_task(page: &Page) {
    page.press("Control+Shift+W");
    expect(&dialog(page)).not().timeout(8_000).to_be_visible();
}

/// What the settings say, where the choice is kept.
#[track_caller]
fn is_kept_open(page: &Page) -> Value {
    page.evaluate("async () => (await window.electronAPI.config.get()).changesHistoryOpen")
}

fn remembered_for_all_tasks() {
    let page = open();
    open_task(&page, "History Section Task");
    page.get_by_test_id("changes-toggle").click();

    // The commits are there while they are folded away, and so their number is known.
    page.get_by_test_id("changes-history-section")
        .wait_visible(10_000);
    let history = history(&page);
    expect(&history).to_have_attribute("aria-expanded", "false");
    expect(&history.get_by_test_id("changes-history-count"))
        .timeout(10_000)
        .to_have_text("3");
    expect(&page.get_by_test_id("commit-graph-panel"))
        .not()
        .to_be_visible();

    // Only commits. The work that is in none has no row here.
    history.click();
    expect(&history).to_have_attribute("aria-expanded", "true");
    expect(&page.get_by_test_id("commit-graph-row"))
        .timeout(10_000)
        .to_have_count(3);
    expect(&page.get_by_test_id("commit-history-uncommitted")).to_have_count(0);
    poll(|| is_kept_open(&page)).to_be(true);

    // It is open in another task too.
    close_task(&page);
    open_task(&page, "History Restored Task");
    expect(&history)
        .timeout(10_000)
        .to_have_attribute("aria-expanded", "true");

    history.click();
    expect(&history).to_have_attribute("aria-expanded", "false");
    poll(|| is_kept_open(&page)).to_be(false);
    page.get_by_test_id("changes-toggle").click();
    close_task(&page);
}

fn old_choice_of_a_task() {
    let page = open();
    page.evaluate(
        "() => window.__zustandStores.config.getState().updateConfig({ changesHistoryOpen: true })",
    );
    // This task has its changes open already, so nothing here clicks on them.
    open_task(&page, "History Restored Task");
    let history = history(&page);
    expect(&history)
        .timeout(10_000)
        .to_have_attribute("aria-expanded", "true");

    history.click();
    expect(&history).to_have_attribute("aria-expanded", "false");
    page.get_by_test_id("changes-toggle").click();
    close_task(&page);
}

fn none_in_the_terminal() {
    let page = open();
    expect(&dialog(&page)).not().to_be_visible();

    open_command_terminal(&page);
    let changes = page.get_by_test_id("command-bar-changes-toggle");
    changes.wait_visible(8_000);
    changes.click();
    page.get_by_test_id("changes-file-tree").wait_visible(8_000);
    expect(&page.get_by_test_id("changes-history-section")).to_have_count(0);
    page.press("Control+Shift+P");
}
