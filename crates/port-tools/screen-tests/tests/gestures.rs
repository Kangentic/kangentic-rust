//! Presses, drags and focus moves that need more than one step to be sure of.
use serde_json::Value;

use crate::expect::{expect, poll, until_it_passes};
use crate::locator::{Area, Find, Locator};
use crate::page::Page;

/// How often a press or a click is tried. On a busy computer one can go nowhere, and no longer wait would bring it back.
const TRIES: usize = 3;

/// Presses a resize handle of the Changes panel, and gives back where it was once the drag has begun. Moves come after that, so
/// that they cannot be earlier than what listens for them.
#[track_caller]
pub fn press_resize_handle(page: &Page, selector: &str) -> Area {
    let handle = page.locator(selector);
    let armed = page.locator(&format!(r#"{selector}[data-resizing="true"]"#));
    for _ in 0..TRIES {
        // This waits until it stands still.
        handle.hover();
        let area = handle.bounding_box();
        page.mouse_down();
        if armed.comes_to_be("attached", 1_500) {
            return area;
        }
        page.mouse_up();
    }
    panic!("{selector} did not begin its drag after {TRIES} presses");
}

/// Presses the port of a card on the Workflows canvas and takes a first step, and returns once the canvas draws a link. It takes a press only
/// while the agent of the workflow does not work.
#[track_caller]
pub fn press_port_to_start_link(page: &Page, port: &Locator) {
    let linking = page.locator(r#"[data-testid="workflow-canvas"][data-linking]"#);
    expect(&page.get_by_test_id("workflow-agent-working"))
        .to_have_attribute("data-working", "false");
    for _ in 0..TRIES {
        port.hover();
        let (x, y) = port.bounding_box().middle();
        page.mouse_down();
        page.mouse_move_in(x + 8.0, y + 8.0, 2);
        if linking.comes_to_be("attached", 5_000) {
            return;
        }
        page.mouse_up();
    }
    panic!("the port did not begin a link after {TRIES} presses");
}

/// Opens History in the Changes panel. Its resize handle is there only while it is open. The graph below it is no sign, because a
/// closed section only cuts it off.
#[track_caller]
pub fn expand_history_section(page: &Page) {
    let toggle = page.get_by_test_id("changes-history-toggle");
    let handle = page.get_by_test_id("changes-history-resize");
    toggle.wait_visible(10_000);
    for _ in 0..TRIES {
        if toggle.get_attribute("aria-expanded").as_deref() != Some("true") {
            toggle.click();
        }
        if handle.comes_to_be("attached", 2_000) {
            return;
        }
    }
    panic!("History did not open after {TRIES} clicks");
}

/// Clicks right after a drop, until `settles` came to be `hidden`, `detached`, `visible` or `attached`. The drag library swallows
/// each click until a timer of 50 ms has rung, which is late on a busy computer, and nothing on the page shows it. A click that
/// landed and did nothing is no failure here: the test's own assertion says it better.
#[track_caller]
pub fn click_past_drag_swallow(target: &Locator, settles: &Locator, state: &str) {
    for turn in 1..=TRIES {
        let clicked = target.try_click(1_500);
        if settles.comes_to_be(state, 1_500) {
            return;
        }
        if let (TRIES, Err(error)) = (turn, clicked) {
            panic!(
                "click, waiting for locator('{}'): {error}",
                target.selector()
            );
        }
    }
}

/// Waits until a drag that the keyboard has just begun can take its next key. The drag library listens for it only after a timer
/// of 0 ms, and this one rings after that.
#[track_caller]
pub fn settle_keyboard_drag(page: &Page) {
    page.evaluate("() => new Promise((resolve) => setTimeout(resolve, 0))");
}

/// Gives an element the focus as somebody with a keyboard does: the last move is that of Tab. The element needs something before
/// it that Tab stops at. Another focus move can come in between, such as that of a terminal, so all of it is tried again.
#[track_caller]
pub fn focus_by_keyboard(page: &Page, selector: &str) {
    let element = page.locator(selector);
    let is_focused =
        || -> Value { element.evaluate("(element) => element === document.activeElement") };
    until_it_passes(15_000, || {
        element.evaluate("(element) => element.focus()");
        page.press("Shift+Tab");
        poll(is_focused).timeout(2_000).to_be(false);
        page.press("Tab");
        poll(is_focused).timeout(2_000).to_be(true);
    });
}

/// The width of the sidebar that it was given, and not the one its animation is at.
#[must_use]
#[track_caller]
pub fn sidebar_style_width(page: &Page) -> f64 {
    page.read(
        "() => parseFloat(document.querySelector('[data-testid=\"sidebar-area\"]').style.width)",
        (),
    )
}
