//! A terminal that comes back under a dialog or the Agent Monitor leaves the keyboard alone. If it took it, the next key, such as the
//! Escape that closes the dialog, would go to an agent that the user cannot see.
use serde_json::{Value, json};

use crate::app::{mark_first_output, open_app, settle_frames};
use crate::expect::{expect, poll};
use crate::layout_change::read_terminal_trace;
use crate::locator::Find;
use crate::page::{Open, Page};
use crate::runner::File;
use crate::values::assert_matches;

pub const FILE: File = File::free(&[
    (
        "a panel terminal arriving under an open Delete confirm leaves focus in the dialog",
        dialog_keeps_the_focus,
    ),
    (
        "a panel terminal arriving under the open Agent Monitor does not take focus",
        monitor_keeps_the_focus,
    ),
]);

const SESSION: &str = "session-running";
/// What one step may take.
const STEP: u64 = 9_000;

/// How often the terminal has asked for what it said before and was made to wait.
#[track_caller]
fn held_reads(page: &Page) -> usize {
    page.read(
        "(session) => (window.__mockScrollbackCalls ?? [])
          .filter((call) => call.sessionId === session && call.gated).length",
        SESSION,
    )
}

/// The app with an agent in the panel, whose terminal waits for what it said before.
#[track_caller]
fn launch() -> Page {
    let how = Open {
        size: Some((1600, 1200)),
        ..Open::default()
    };
    let seed = include_str!("seeds/terminal_arrival_focus_hidden.js");
    let page = open_app(&how, &[seed]);
    page.locator(r#"[data-swimlane-name="Executing"]"#)
        .wait_visible(10_000);
    let pane = page.get_by_test_id("terminal-session-pane");
    pane.wait_visible(STEP);
    // Only a terminal that is open loads again when its cover goes, and that is the arrival these cases are about.
    pane.locator(".xterm").first().wait_attached(STEP);

    let before = held_reads(&page);
    mark_first_output(&page, SESSION);
    poll(|| held_reads(&page))
        .timeout(STEP)
        .until(|held| *held > before);
    page
}

/// What the app decided on the focus each time the terminal had loaded again.
#[track_caller]
fn decisions(page: &Page) -> Vec<Value> {
    read_terminal_trace(page, 0, &["arrival-focus"])
        .into_iter()
        .filter(|one| one.session_id.as_deref() == Some(SESSION) && one.detail["site"] == "reload")
        .map(|one| one.detail)
        .collect()
}

/// Lets the terminal arrive, now that something lies over it. It is told that nobody sees it, and does not get the focus.
#[track_caller]
fn arrive_unseen(page: &Page) {
    // Nothing was decided before it was covered. The app also gives up waiting after a while and decides then, which is another way in.
    assert_eq!(decisions(page), Vec::<Value>::new());
    let mut given_up = read_terminal_trace(page, 0, &["replay-watchdog"]);
    given_up.retain(|one| one.session_id.as_deref() == Some(SESSION));
    assert_eq!(given_up.len(), 0);
    page.evaluate("() => { window.__releaseScrollbackGate(); }");

    poll(|| decisions(page).len())
        .timeout(STEP)
        .until(|count| *count > 0);
    // The focus would move one frame after the decision.
    settle_frames(page, 2);
    let last = decisions(page).pop().unwrap_or_default();
    assert_matches(
        &last,
        &json!({ "allow": false, "reason": "hidden", "terminalVisible": false }),
    );
    assert!(!is_focus_in(page, ".xterm"));
}

#[track_caller]
fn is_focus_in(page: &Page, selector: &str) -> bool {
    page.read(
        "(selector) => !!document.activeElement?.closest(selector)",
        selector,
    )
}

fn dialog_keeps_the_focus() {
    let page = launch();
    page.locator(r#"[data-board-lanes] [data-task-id="task-plain"]"#)
        .right_click();
    page.get_by_test_id("context-delete-task").click();
    expect(&page.get_by_test_id("delete-task-dialog")).to_be_visible();

    arrive_unseen(&page);
    assert!(is_focus_in(&page, r#"[data-testid="delete-task-dialog"]"#));
}

fn monitor_keeps_the_focus() {
    let page = launch();
    page.get_by_test_id("agent-monitor-button").click();
    page.get_by_test_id("monitor-page").wait_visible(STEP);

    arrive_unseen(&page);
}
