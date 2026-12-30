//! A terminal can go away while the mouse button is still down in it. What it listened to on the whole page goes with it, or each later
//! click anywhere in the window is an error.
use serde_json::json;

use crate::app::{mark_first_output, open_app, written_to_session};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Page, unexpected_errors};
use crate::runner::File;
use crate::terminal::{
    Setup, fire_session_data, launch_with_transient, open_transient, usual_window,
};
use crate::values::Soft;

pub const FILE: File = File::free(&[
    (
        "disposing a terminal mid-press leaves no document mouse listener to throw on later clicks",
        command_terminal_leaves_nothing,
    ),
    (
        "a terminal in the Monitor pop-out reports the wheel and leaves no document mouse listener when disposed mid-press",
        monitor_window_leaves_nothing,
    ),
]);

const SESSION: &str = "session-mouse";
const POP_OUT_SESSION: &str = "session-pop-out";
/// With these an agent asks for each click, drag, move and turn of the wheel.
const MOUSE_MODES: &str = "\u{1b}[?1000h\u{1b}[?1002h\u{1b}[?1003h\u{1b}[?1006h";

/// Has the agent ask for the mouse. What comes while the terminal still loads is dropped, so it asks again until the terminal says yes.
#[track_caller]
fn ask_for_the_mouse(page: &Page, terminal: &Locator, session: &str) {
    let is_asked = || {
        fire_session_data(page, session, MOUSE_MODES);
        terminal.evaluate("(element) => element.classList.contains('enable-mouse-events')") == true
    };
    poll(is_asked).timeout(10_000).pauses(&[250]).to_be(true);
}

/// How many listeners for the mouse the document has right now. Only the browser itself can tell.
#[track_caller]
fn document_listeners(page: &Page) -> usize {
    let group = "mouse-listeners";
    let document = page.send(
        "Runtime.evaluate",
        json!({ "expression": "document", "objectGroup": group }),
    );
    let id = &document["result"]["objectId"];
    let found = page.send("DOMDebugger.getEventListeners", json!({ "objectId": id }));
    page.send(
        "Runtime.releaseObjectGroup",
        json!({ "objectGroup": group }),
    );
    let listeners = found["listeners"].as_array().expect("a list of listeners");
    listeners
        .iter()
        .filter(|one| one["type"] == "mouseup" || one["type"] == "mousemove")
        .count()
}

/// Presses the button where the mouse is, and keeps it down. The terminal then listens on the document. Gives the number from before.
#[track_caller]
fn hold_the_button(page: &Page) -> usize {
    let before = document_listeners(page);
    page.mouse_down();
    assert!(document_listeners(page) > before);
    before
}

/// The terminal has gone, and nothing of it listens or fails, whatever the mouse does now.
#[track_caller]
fn expect_nothing_left(page: &Page, before: usize, (x, y): (f64, f64)) {
    // Both are looked at, because the errors say what a listener that stayed has done.
    let mut soft = Soft::default();
    soft.check(|| assert_eq!(document_listeners(page), before));
    page.mouse_move(x + 40.0, y + 20.0);
    page.mouse_up();
    page.mouse_click(x - 60.0, y);
    page.mouse_click(x + 60.0, y + 40.0);
    soft.check(|| assert_eq!(unexpected_errors(), [""; 0]));
    soft.end();
}

fn command_terminal_leaves_nothing() {
    let setup = Setup::new("project-mouse", "Dispose Mouse Tracking", SESSION);
    let page = launch_with_transient(&usual_window(), &setup);
    let window = open_transient(&page, SESSION);
    ask_for_the_mouse(&page, &window.locator(".xterm").first(), SESSION);

    let place = window
        .locator(".xterm-screen")
        .first()
        .bounding_box()
        .middle();
    page.mouse_move(place.0, place.1);
    let before = hold_the_button(&page);

    page.evaluate(
        "() => { window.__zustandStores.session.getState().setCommandBarVisible(false); }",
    );
    expect(&window).to_have_count(0);
    expect(&page.locator(".xterm")).to_have_count(0);
    expect_nothing_left(&page, before, place);
}

fn monitor_window_leaves_nothing() {
    let seed = include_str!("seeds/terminal_dispose_mouse_tracking.js");
    let page = open_app(&usual_window(), &[seed]);
    let title = page
        .locator(&format!(r#"[data-session-id="{POP_OUT_SESSION}"]"#))
        .get_by_test_id("monitor-card-title");
    title.wait_visible(15_000);
    // It is the window of the Monitor, and not the board with the Monitor over it.
    expect(&page.locator(r#"[data-swimlane-name="To Do"]"#)).to_have_count(0);
    title.click();

    let layer = page.locator("#monitor-detail-layer-root");
    let terminal = layer.locator(".xterm").first();
    terminal.wait_attached(10_000);
    mark_first_output(&page, POP_OUT_SESSION);
    ask_for_the_mouse(&page, &terminal, POP_OUT_SESSION);

    let place = layer
        .locator(".xterm-screen")
        .first()
        .bounding_box()
        .middle();
    page.mouse_move(place.0, place.1);
    page.mouse_wheel(0.0, -120.0);
    // The agent hears of the wheel in the form that it asked for.
    poll(|| written_to_session(&page, POP_OUT_SESSION).contains("\u{1b}[<64;")).to_be(true);

    let before = hold_the_button(&page);
    page.evaluate(
        "() => {
          const state = window.__zustandStores.monitorWindows.getState();
          for (const id of Object.keys(state.windows)) state.closeWindow(id);
        }",
    );
    expect(&layer.locator(".xterm")).to_have_count(0);
    expect_nothing_left(&page, before, place);
}
