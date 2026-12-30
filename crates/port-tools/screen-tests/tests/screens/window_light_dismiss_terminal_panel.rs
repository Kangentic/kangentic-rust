//! A click in the terminal panel while a task window is open. Without these a click into the terminal of an agent, to type there,
//! would close the window beside it.
use serde_json::{Value, json};

use crate::board::{set_light_dismiss, wait_for_sessions};
use crate::expect::{expect, poll};
use crate::light_dismiss::{clean_click, expect_still_open, open_window, poll_windows};
use crate::locator::{Find, Locator, Role};
use crate::one_agent::OneAgent;
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "with no session the panel takes no height and has no drag edge",
        without_session,
    ),
    (
        "a live terminal pane in the bottom panel does NOT dismiss the open task-detail window",
        terminal,
    ),
    (
        "the bottom panel's ContextBar dead space does NOT dismiss the open task-detail window (regression guard)",
        bar_below_the_terminal,
    ),
    (
        "selecting the Activity tab makes the panel dead space light-dismiss the open task-detail window",
        activity_tab,
    ),
]);

const TERMINAL: &str = r#"[data-testid="terminal-session-pane"]"#;

/// The terminal of an agent in the panel, and the window of another task beside it. That task never had an agent, because the window
/// of one with an agent takes the terminal out of the panel.
#[track_caller]
fn open_beside_terminal() -> Page {
    let page = OneAgent {
        lane: Some("Executing"),
        task: json!({ "title": "Live Session Task" }),
        session: json!({ "isolatedSwimlaneId": null }),
        activity: Some("idle"),
        after: include_str!("seeds/window_light_dismiss_terminal_panel.js").to_owned(),
        ..OneAgent::default()
    }
    .launch();
    wait_for_sessions(&page);
    set_light_dismiss(&page, "single");
    open_window(&page, "No Session Task");
    poll_windows(&page, 1);
    page.locator(TERMINAL).wait_visible(5_000);
    page
}

fn panel(page: &Page) -> Locator {
    page.get_by_test_id("terminal-panel-container")
}

/// The panel has nothing to show then, and the board gets its room.
fn without_session() {
    let page = OneAgent {
        without_session: true,
        task: json!({ "title": "Empty Panel Task", "agent": null }),
        ..OneAgent::default()
    }
    .launch();
    let empty = page.get_by_test_id("terminal-panel-empty");
    expect(&empty).to_be_attached();
    expect(&empty).to_have_attribute("data-state", "no-sessions");
    expect(&empty).to_have_text("");
    expect(&panel(&page)).to_have_attribute("data-collapsed", "true");
    let height =
        || -> Value { panel(&page).evaluate("(panel) => panel.getBoundingClientRect().height") };
    poll(height).until(|height| height.as_f64().is_some_and(|height| height < 1.0));
    expect(&page.get_by_test_id("terminal-resize-handle")).to_have_count(0);
}

fn terminal() {
    let page = open_beside_terminal();
    // Around the terminal, where a cover can lie while the agent starts.
    clean_click(&page, TERMINAL);
    expect_still_open(&page, 1, "Live Session Task");

    let inside = format!("{TERMINAL} .xterm");
    page.locator(&inside).first().wait_visible(5_000);
    clean_click(&page, &inside);
    expect_still_open(&page, 1, "Live Session Task");
}

/// The bar lies beside the terminal and not in it, so it needs a mark of its own. Its words show no hand under the pointer.
fn bar_below_the_terminal() {
    let page = open_beside_terminal();
    let selector = r#"[data-testid="terminal-panel-container"] [data-testid="usage-bar"]"#;
    let bar = page.locator(selector);
    bar.wait_visible(5_000);
    expect(&bar).to_have_count(1);
    // A window with an agent has such a bar too. This one has none, so the click goes to the bar of the panel.
    let bar_of_window = page
        .get_by_test_id("task-detail-dialog")
        .get_by_test_id("usage-bar");
    expect(&bar_of_window).to_have_count(0);
    clean_click(&page, selector);
    expect_still_open(&page, 1, "Live Session Task");
}

/// Only the terminal is no place to dismiss on. Without one the panel is like the rest of the app.
fn activity_tab() {
    let page = open_beside_terminal();
    page.get_by_role(&Role::exactly("button", "Activity"))
        .click();
    page.locator(TERMINAL).wait_hidden(5_000);
    // The list of what happened, which has no test id. Nothing else has all of these classes.
    clean_click(
        &page,
        ".h-full.w-full.bg-surface.flex.flex-col.font-mono.px-2",
    );
    poll_windows(&page, 0);
}
