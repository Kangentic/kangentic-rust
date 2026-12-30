//! Without these a Browser pane can load its page before it has the cookies of the project, wait for them for good, or go blank again
//! while the user looks at it.
use serde_json::{Value, json};

use crate::app::fill;
use crate::browser_pane::{PROJECT, TASK, card, open, pane, request_open, toggle};
use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;
use crate::steps::{pause, set_timeout};

pub const FILE: File = File::free(&[
    (
        "BrowserPane jar-sync mount gate > while ensureJar is pending, the pane shows the jar-syncing gate and withholds the pane mount",
        waits,
    ),
    (
        "BrowserPane jar-sync mount gate > resolving ensureJar mounts the pane and clears the jar-syncing gate",
        opens_with_the_answer,
    ),
    (
        "BrowserPane jar-sync mount gate > a hung ensureJar still mounts the pane once the 3s cap fires",
        opens_without_an_answer,
    ),
    (
        "BrowserPane jar-sync mount gate > when ensureJar is not exposed by the main bridge, the pane degrades immediately instead of waiting on the 3s cap",
        opens_without_a_question,
    ),
    (
        "BrowserPane jar-sync mount gate > once mounted, the pane is never re-blanked by a BrowserPane re-render",
        stays_open,
    ),
]);

/// Opens the task and its pane, which then waits for the cookies.
#[track_caller]
fn open_gate(is_missing: bool) -> Page {
    let seed = fill(
        include_str!("seeds/browser_pane_jar_sync_gate.js"),
        &[("IS_MISSING", &is_missing.to_string())],
    );
    let page = open(&[&seed]);
    card(&page).click();
    page.get_by_test_id("task-detail-dialog")
        .wait_visible(5_000);
    toggle(&page).click();
    page
}

/// What the pane shows while it waits.
fn gate(page: &Page) -> Locator {
    page.get_by_test_id("browser-pane-jar-syncing")
}

#[track_caller]
fn answer(page: &Page) {
    page.evaluate(
        "() => {
          if (!window.__jarSyncResolve) throw new Error('the pane never asked for the cookies');
          window.__jarSyncResolve();
        }",
    );
}

fn waits() {
    let page = open_gate(false);
    gate(&page).wait_visible(5_000);
    expect(&pane(&page)).to_have_count(0);

    // The original asks twice in a build for developers.
    let asked: Vec<Value> = page.read("() => window.__jarSyncCalls", ());
    assert!(!asked.is_empty(), "the pane never asked for the cookies");
    for question in asked {
        assert_eq!(question, json!({ "taskId": TASK, "projectId": PROJECT }));
    }
}

fn opens_with_the_answer() {
    let page = open_gate(false);
    let gate = gate(&page);
    gate.wait_visible(5_000);

    answer(&page);

    pane(&page).wait_visible(5_000);
    expect(&gate).to_have_count(0);
}

/// The pane waits 3 s at most.
fn opens_without_an_answer() {
    set_timeout(20_000);
    let page = open_gate(false);
    pane(&page).wait_visible(8_000);
    expect(&gate(&page)).to_have_count(0);
}

/// A page can be newer than its core. Then the pane opens at once, well before the 3 s it would wait for an answer.
fn opens_without_a_question() {
    let page = open_gate(true);
    pane(&page).wait_visible(1_500);
    expect(&gate(&page)).to_have_count(0);
}

fn stays_open() {
    let page = open_gate(false);
    let gate = gate(&page);
    gate.wait_visible(5_000);
    answer(&page);
    let pane = pane(&page);
    pane.wait_visible(5_000);

    // This draws the whole pane again and asks for its address anew. What the user does inside it draws only a part.
    request_open(&page, [PROJECT, TASK]);

    // Nothing shows that it is over, so this looks for half a second.
    for _ in 0..5 {
        assert_eq!(gate.count(), 0);
        pause(100);
    }
    expect(&pane).to_be_visible();
}
