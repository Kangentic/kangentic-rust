//! The Browser button of a task's window. Without these a project that turned the browser off still offers it, or the browser and the
//! changes fight for the same half of the window.
use crate::app::{fill, launch_seeded};
use crate::expect::expect;
use crate::locator::Find;
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Browser pill gate (browser.enabled = true) > Browser and Changes are mutually exclusive",
        one_at_a_time,
    ),
    (
        "Browser pill gate (browser.enabled = false) > pill is hidden when browser.enabled is false",
        hidden_when_off,
    ),
]);

/// The board of a project with a task whose agent runs.
#[track_caller]
fn open(is_enabled: bool) -> Page {
    let page = launch_seeded(&fill(
        include_str!("seeds/browser_pill_gate.js"),
        &[("ENABLED", &is_enabled.to_string())],
    ));
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .wait_visible(10_000);
    page
}

#[track_caller]
fn open_task(page: &Page) {
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator("text=Pill Gate Task")
        .first()
        .click();
    page.get_by_test_id("task-detail-dialog")
        .wait_visible(5_000);
}

fn one_at_a_time() {
    let page = open(true);
    // With an address the pane shows a page, and not the prompt for one.
    page.evaluate(
        "() => { window.__mockBrowser.seedTaskUrl('task-browser-pill', 'http://localhost:5173'); }",
    );
    open_task(&page);
    let browser = page.get_by_test_id("browser-toggle");
    let changes = page.get_by_test_id("changes-toggle");
    expect(&browser).to_be_visible();
    expect(&changes).to_be_visible();

    // This button is there only while the changes are open.
    let expand = page.get_by_test_id("changes-expand");
    changes.click();
    expect(&expand).to_be_visible();

    browser.click();
    expect(&page.get_by_test_id("browser-pane")).to_be_visible();
    expect(&expand).to_be_hidden();

    changes.click();
    expect(&expand).to_be_visible();
    // The pane is not gone. It waits transparent in a place of its own, so that an agent that works in it goes on. A transparent
    // element counts as visible, so this looks for the place.
    expect(&page.get_by_test_id("task-detail-browser-held")).to_have_count(1);
}

fn hidden_when_off() {
    let page = open(false);
    open_task(&page);
    // The other button shows that the head of the window is drawn.
    expect(&page.get_by_test_id("changes-toggle")).to_be_visible();
    expect(&page.get_by_test_id("browser-toggle")).to_be_hidden();
}
