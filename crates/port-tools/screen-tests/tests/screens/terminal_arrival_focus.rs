//! When a task's window opens, the panel below changes to another agent, whose terminal arrives a moment later. It must not take the
//! keyboard from the window, or what the user types goes to the wrong agent. One that the user asked for does take it.
use serde_json::{Value, json};

use crate::app::{fill, mark_first_output, open_app, settle_frames};
use crate::expect::{expect, poll};
use crate::layout_change::read_terminal_trace;
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "a delayed background replay does not steal focus from a just-opened task detail",
        late_terminal_takes_no_focus,
    ),
    (
        "clicking a bottom-panel tab still focuses its terminal while a detail window is open",
        clicked_tab_takes_the_focus,
    ),
    (
        "re-expanding the bottom panel focuses its terminal while a detail window is open",
        expanded_panel_takes_the_focus,
    ),
    (
        "a terminal whose replay the watchdog pre-empts still takes arrival focus",
        given_up_replay_takes_the_focus,
    ),
]);

/// The task whose window opens. The panel begins with its agent and has to let it go.
const DETAIL: &str = "session-detail";
/// The agent that the panel takes then.
const FALLBACK: &str = "session-fallback";
const OTHER: &str = "session-other";
/// How much later than the others the panel's next terminal gets what it said before, in milliseconds.
const DELAY: u64 = 250;
/// What one step may take.
const STEP: u64 = 8_000;

/// The app with three agents, and what the core takes for what each said before.
#[track_caller]
fn launch(delays: &Value) -> Page {
    let how = Open {
        size: Some((1600, 1500)),
        ..Open::default()
    };
    let seed = fill(
        include_str!("seeds/terminal_arrival_focus.js"),
        &[("DELAYS", &delays.to_string())],
    );
    let page = open_app(&how, &[&seed]);
    page.wait_for_selector("text=Kangentic", 10_000);
    page.locator(r#"[data-swimlane-name="Executing"]"#)
        .wait_visible(10_000);
    page.get_by_test_id("terminal-session-pane")
        .wait_visible(STEP);
    page
}

/// Opens the window of the first task, and gives its frame.
#[track_caller]
fn open_detail(page: &Page) -> Locator {
    page.locator("text=Arrival Detail").first().click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(STEP);
    page.locator(r#"[data-testid^="window-frame-"]"#)
        .having(&dialog)
}

/// The panel while it shows this session. The one that goes away has loaded long ago, so it must not be taken for the new one.
fn pane_of(page: &Page, session: &str) -> Locator {
    page.locator(&format!(
        r#"[data-testid="terminal-session-pane"][data-session-id="{session}"]"#
    ))
}

#[track_caller]
fn click_tab(page: &Page, session: &str) {
    page.locator(&format!(
        r#"[data-testid="terminal-session-tab"][data-session-id="{session}"]"#
    ))
    .click();
}

/// Where a terminal takes its keys.
fn keys_of(scope: &Locator) -> Locator {
    scope.locator(".xterm-helper-textarea").first()
}

/// The veil over a terminal goes when it has loaded what it said before.
#[track_caller]
fn expect_loaded(scope: &Locator) {
    expect(&scope.get_by_test_id("terminal-replay-veil"))
        .timeout(STEP)
        .to_have_count(0);
}

/// What the app noted of this kind for the panel's next terminal.
#[track_caller]
fn noted(page: &Page, event: &str) -> Vec<Value> {
    read_terminal_trace(page, 0, &[event])
        .into_iter()
        .filter(|one| one.session_id.as_deref() == Some(FALLBACK))
        .map(|one| one.detail)
        .collect()
}

fn late_terminal_takes_no_focus() {
    let page = launch(&json!({ FALLBACK: DELAY }));
    // An agent that is on screen already has one arrival. One that is still covered gets a second when the cover goes.
    mark_first_output(&page, DETAIL);
    mark_first_output(&page, FALLBACK);

    let frame = open_detail(&page);
    let pane = pane_of(&page, FALLBACK);
    keys_of(&pane).wait_attached(STEP);
    expect_loaded(&frame);
    expect(&keys_of(&frame)).timeout(STEP).to_be_focused();

    expect_loaded(&pane);
    // It would take the focus one frame after it has loaded.
    settle_frames(&page, 2);
    expect(&keys_of(&frame)).to_be_focused();
    expect(&keys_of(&pane)).not().to_be_focused();

    // Without the delay it would have been the first, and nothing above would say much.
    let delays: Vec<u64> = page.read(
        "(session) => (window.__mockScrollbackCalls ?? [])
          .filter((call) => call.sessionId === session).map((call) => call.delay)",
        FALLBACK,
    );
    assert!(!delays.is_empty());
    assert_eq!(delays.iter().max(), Some(&DELAY));
}

fn clicked_tab_takes_the_focus() {
    let page = launch(&json!({ FALLBACK: DELAY }));
    let frame = open_detail(&page);
    for session in [DETAIL, FALLBACK, OTHER] {
        mark_first_output(&page, session);
    }
    expect_loaded(&frame);

    // The panel shows another one, so the terminal of this tab is new.
    click_tab(&page, OTHER);
    let pane = pane_of(&page, OTHER);
    expect_loaded(&pane);
    expect(&keys_of(&pane)).timeout(STEP).to_be_focused();
}

fn expanded_panel_takes_the_focus() {
    let page = launch(&json!({}));
    mark_first_output(&page, DETAIL);
    mark_first_output(&page, FALLBACK);

    let frame = open_detail(&page);
    expect_loaded(&frame);
    expect(&keys_of(&frame)).timeout(STEP).to_be_focused();
    let pane = pane_of(&page, FALLBACK);
    pane.wait_visible(STEP);
    expect_loaded(&pane);

    page.locator(r#"button[aria-label="Collapse terminal panel"]"#)
        .click();
    // A closed panel takes its terminal away, a moment after it cannot be seen any more. Opened before that, it would keep the old one.
    pane.wait_detached(STEP);
    page.locator(r#"button[aria-label="Expand terminal panel"]"#)
        .click();
    // The panel is there only when it has its height. Before that there is no veil either.
    pane.wait_visible(STEP);
    expect_loaded(&pane);
    expect(&keys_of(&pane)).timeout(STEP).to_be_focused();
}

/// The app stops waiting for what a terminal said before after five seconds. The terminal has arrived then too, and nobody asks a second
/// time whether it may have the focus.
fn given_up_replay_takes_the_focus() {
    set_timeout(90_000);
    let page = launch(&json!({}));
    // The other one stays covered. Its arrival is when that cover goes.
    mark_first_output(&page, DETAIL);
    open_detail(&page);
    let pane = pane_of(&page, FALLBACK);
    pane.wait_visible(STEP);
    // It shows this one already, so the click only says that the user wants it.
    click_tab(&page, FALLBACK);

    page.evaluate_with(
        "(delays) => { window.__mockScrollbackDelayMs = delays; }",
        json!({ FALLBACK: 5_500 }),
    );
    mark_first_output(&page, FALLBACK);
    poll(|| noted(&page, "replay-watchdog").len())
        .timeout(20_000)
        .until(|count| *count > 0);
    expect(&keys_of(&pane)).timeout(STEP).to_be_focused();

    // It came by this way and no other.
    let mut granted = noted(&page, "arrival-focus");
    granted.retain(|one| one["site"] == "replay-watchdog" && one["allow"] == true);
    assert_eq!(granted.len(), 1, "{granted:?}");
}
