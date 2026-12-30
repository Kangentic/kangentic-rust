//! The keys and the bar of the Browser pane. Without these a key acts on a page the user is not looking at, a line break in a note
//! sends it, or a button that does nothing says no reason.
use serde_json::json;

use crate::browser_pane::{
    GUEST, attach_guest, calls, open, pane, reset_with_url, send_escape, show_pane, task_window,
};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "BrowserPaneActive keyboard shortcuts - form-field guards > Ctrl+Enter outside the note input does NOT trigger send",
        send_key_elsewhere,
    ),
    (
        "BrowserPaneActive keyboard shortcuts - form-field guards > Shift+Enter in the note input does NOT trigger send",
        line_break_in_a_note,
    ),
    (
        "BrowserPaneActive keyboard shortcuts - form-field guards > Ctrl+Shift+C in the URL bar (INPUT) does NOT turn Mark on",
        mark_key_in_the_address,
    ),
    (
        "BrowserPaneActive keyboard shortcuts - Esc handling > Esc at document level reaches the window close when Mark is NOT on",
        escape,
    ),
    (
        "BrowserPaneActive keyboard shortcuts - URL input Enter > pressing Enter in the URL input with an unparseable URL surfaces an error",
        wrong_address,
    ),
    (
        "BrowserPaneActive zoom controls > toolbar buttons step zoom and the % button resets to 100%",
        zoom_buttons,
    ),
    (
        "BrowserPaneActive zoom controls > Ctrl+= and Ctrl+0 work when focus is inside the pane",
        zoom_keys_with_focus,
    ),
    (
        "BrowserPaneActive zoom controls > Ctrl+= does NOT fire when the pane is neither hovered nor focused",
        zoom_key_elsewhere,
    ),
    (
        "BrowserPaneActive zoom controls > Ctrl+= fires when pane is hovered but no element inside has focus",
        zoom_key_with_the_mouse,
    ),
    (
        "BrowserPaneActive toolbar tips > zoom tips carry the shortcut and the wheel line until a limit, then give the reason",
        zoom_tips,
    ),
    (
        "BrowserPaneActive toolbar tips > back and forward say why they are off, and describe nothing once there is history",
        history_tips,
    ),
    (
        "BrowserPaneActive toolbar tips > the bar's Undo is off until a mark exists, and a stroke's Undo puts the single row back",
        undo,
    ),
    (
        "BrowserPaneActive keyboard shortcuts - pane-active gating (Mark) > Ctrl+Shift+C does NOT turn Mark on when the pane is neither hovered nor focused",
        mark_key_elsewhere,
    ),
    (
        "BrowserPaneActive Mark shortcut typed into the page > a Mark shortcut from this pane's guest toggles Mark and sends the page nothing, and one from another guest does not",
        mark_key_in_the_page,
    ),
]);

/// The task with its pane open and no guest in it.
#[track_caller]
fn open_with_pane() -> Page {
    let page = open(&[]);
    reset_with_url(&page);
    show_pane(&page);
    page
}

fn dialog(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

fn address(page: &Page) -> Locator {
    page.get_by_test_id("browser-url-input")
}

fn note(page: &Page) -> Locator {
    page.get_by_test_id("browser-note-input")
}

/// The button that turns Mark on and off.
fn mark(page: &Page) -> Locator {
    page.get_by_test_id("browser-inspect-toggle")
}

/// The percentage, which is the button back to 100% too.
fn zoom(page: &Page) -> Locator {
    page.get_by_test_id("browser-zoom-reset")
}

fn zoom_in(page: &Page) -> Locator {
    page.get_by_test_id("browser-zoom-in")
}

fn zoom_out(page: &Page) -> Locator {
    page.get_by_test_id("browser-zoom-out")
}

#[track_caller]
fn blur_everything(page: &Page) {
    page.evaluate("() => { document.activeElement?.blur?.(); }");
}

/// The mouse goes into the pane first, so that it surely leaves it, and nothing in the pane has the focus.
#[track_caller]
fn leave_the_pane(page: &Page) {
    let (x, y) = pane(page).bounding_box().middle();
    page.mouse_move(x, y);
    blur_everything(page);
    page.mouse_move(0.0, 0.0);
}

/// The same key in the terminal is a line break there. Only a note may take it as Send.
fn send_key_elsewhere() {
    let page = open_with_pane();
    address(&page).click();
    // To the document itself, because a terminal would keep it.
    page.evaluate(
        "() => {
          document.dispatchEvent(new KeyboardEvent('keydown', {
            key: 'Enter', ctrlKey: true, bubbles: true, cancelable: true,
          }));
        }",
    );
    expect(&pane(&page)).to_be_visible();
    expect(&dialog(&page)).to_be_visible();
}

fn line_break_in_a_note() {
    let page = open_with_pane();
    note(&page).fill("test note");
    note(&page).click();
    page.press("Shift+Enter");
    expect(&pane(&page)).to_be_visible();
    expect(&dialog(&page)).to_be_visible();
}

fn mark_key_in_the_address() {
    let page = open_with_pane();
    expect(&mark(&page)).to_have_attribute("aria-pressed", "false");
    address(&page).click();
    page.press("Control+Shift+c");
    expect(&mark(&page)).to_have_attribute("aria-pressed", "false");
    expect(&dialog(&page)).to_be_visible();
    expect(&pane(&page)).to_be_visible();
}

/// While Mark is on, Escape ends it. Else it closes the window.
fn escape() {
    let page = open_with_pane();
    send_escape(&page);
    // The agent runs, so the window is only parked, which looks visible to the browser. One that is gone is closed too.
    let is_closed = || {
        let window = task_window(&page);
        window.is_null() || window["parked"] == true
    };
    poll(is_closed).timeout(3_000).to_be(true);
}

fn wrong_address() {
    let page = open_with_pane();
    address(&page).fill(":bad");
    page.evaluate(
        "() => {
          const keep = (event) => { window.__submitted = event; };
          window.addEventListener('submit', keep, { capture: true, once: true });
        }",
    );
    address(&page).press("Enter");
    // The pane takes the address. A form that nobody stops loads the page anew.
    assert_eq!(
        page.evaluate("() => window.__submitted?.defaultPrevented"),
        true
    );
    expect(&page.get_by_text(pattern("Invalid URL:", "")))
        .timeout(3_000)
        .to_be_visible();
    expect(&pane(&page)).to_be_visible();
}

fn zoom_buttons() {
    let page = open_with_pane();
    let zoom = zoom(&page);
    expect(&zoom).to_have_text("100%");
    zoom_in(&page).click();
    expect(&zoom).to_have_text("110%");
    zoom_in(&page).click();
    expect(&zoom).to_have_text("125%");
    zoom.click();
    expect(&zoom).to_have_text("100%");
    zoom_out(&page).click();
    expect(&zoom).to_have_text("90%");
}

fn zoom_keys_with_focus() {
    let page = open_with_pane();
    let zoom = zoom(&page);
    expect(&zoom).to_have_text("100%");
    zoom.focus();
    page.press("Control+=");
    expect(&zoom).to_have_text("110%");
    page.press("Control+0");
    expect(&zoom).to_have_text("100%");
}

fn zoom_key_elsewhere() {
    let page = open_with_pane();
    let zoom = zoom(&page);
    // Away from 100%, so that a key which gets through shows.
    zoom_in(&page).click();
    expect(&zoom).to_have_text("110%");
    leave_the_pane(&page);
    page.press("Control+0");
    expect(&zoom).to_have_text("110%");
}

fn zoom_key_with_the_mouse() {
    let page = open_with_pane();
    let zoom = zoom(&page);
    expect(&zoom).to_have_text("100%");
    // It lies in the bar, where nothing covers it.
    zoom.hover();
    blur_everything(&page);
    page.press("Control+=");
    expect(&zoom).to_have_text("110%");
}

/// A tip leaves out what the button's own name says already. So the keys and the line about the wheel are all of it.
fn zoom_tips() {
    let page = open_with_pane();
    let (zoom, smaller, larger) = (zoom(&page), zoom_out(&page), zoom_in(&page));
    let smaller_tip = "Ctrl+-\nOr Ctrl+scroll wheel";
    let larger_tip = "Ctrl+=\nOr Ctrl+scroll wheel";
    expect(&zoom).to_have_text("100%");
    expect(&smaller).to_have_accessible_description(smaller_tip);
    expect(&larger).to_have_accessible_description(larger_tip);

    for percent in ["90%", "80%", "75%", "67%", "50%", "33%", "25%"] {
        smaller.click();
        expect(&zoom).to_have_text(percent);
    }
    expect(&smaller).to_be_disabled();
    expect(&smaller).to_have_accessible_description("Already at the smallest zoom");
    expect(&larger).to_have_accessible_description(larger_tip);

    zoom.click();
    expect(&zoom).to_have_text("100%");
    expect(&smaller).to_be_enabled();
    expect(&smaller).to_have_accessible_description(smaller_tip);

    for percent in [
        "110%", "125%", "150%", "175%", "200%", "250%", "300%", "400%", "500%",
    ] {
        larger.click();
        expect(&zoom).to_have_text(percent);
    }
    expect(&larger).to_be_disabled();
    expect(&larger).to_have_accessible_description("Already at the largest zoom");
    expect(&smaller).to_have_accessible_description(smaller_tip);
}

fn history_tips() {
    let page = open_with_pane();
    let back = page.get_by_role(&Role::exactly("button", "Back"));
    let forward = page.get_by_role(&Role::exactly("button", "Forward"));
    expect(&back).to_be_disabled();
    expect(&back).to_have_accessible_description("No earlier page");
    expect(&forward).to_be_disabled();
    expect(&forward).to_have_accessible_description("No forward page");

    // The pane saves no address of this kind.
    page.evaluate(
        r#"() => {
          const element = document.querySelector('[data-testid="browser-webview"]');
          if (!element) throw new Error('the pane has no webview');
          Object.assign(element, { getURL: () => 'about:blank', canGoBack: () => true, canGoForward: () => true });
          element.dispatchEvent(new Event('did-navigate'));
        }"#,
    );
    // The word on the button is all there is to say now.
    expect(&back).to_be_enabled();
    expect(&back).to_have_accessible_description("");
    expect(&forward).to_be_enabled();
    expect(&forward).to_have_accessible_description("");
}

fn undo() {
    let page = open_with_pane();
    let undo = page.get_by_test_id("annotation-undo");
    expect(&undo).to_be_disabled();
    expect(&note(&page)).to_be_visible();

    // A stroke moves the outline in the page, and the guest here can run nothing.
    page.evaluate(
        r#"() => {
          const element = document.querySelector('[data-testid="browser-webview"]');
          if (!element) throw new Error('the pane has no webview');
          element.executeJavaScript = () => Promise.resolve();
        }"#,
    );
    mark(&page).click();
    let canvas = page.get_by_test_id("browser-overlay").bounding_box();
    page.mouse_move(canvas.x + 40.0, canvas.y + 140.0);
    page.mouse_down();
    page.mouse_move_in(canvas.x + 120.0, canvas.y + 190.0, 4);
    page.mouse_up();

    // The list of marks took the place of the single row.
    expect(&page.get_by_test_id("annotation-row-1")).to_be_visible();
    expect(&note(&page)).to_have_count(0);
    expect(&undo).to_be_enabled();

    undo.click();
    expect(&page.get_by_test_id("annotation-composer")).to_have_count(0);
    expect(&note(&page)).to_be_visible();
    expect(&undo).to_be_disabled();
}

/// Several panes can be there at once. The key is for the one that is in use.
fn mark_key_elsewhere() {
    let page = open_with_pane();
    expect(&mark(&page)).to_have_attribute("aria-pressed", "false");
    leave_the_pane(&page);
    page.press("Control+Shift+c");
    expect(&mark(&page)).to_have_attribute("aria-pressed", "false");
    expect(&pane(&page)).to_be_visible();
}

/// A key typed into the page never reaches the app. The core sees it there and says whose guest it was.
fn mark_key_in_the_page() {
    let page = open_with_pane();
    attach_guest(&page);
    poll(|| calls(&page, "register")).until(|count| *count > 0);
    page.evaluate(
        r#"() => {
          const element = document.querySelector('[data-testid="browser-webview"]');
          if (!element) throw new Error('the pane has no webview');
          window.__guestScripts = [];
          element.executeJavaScript = (code) => {
            window.__guestScripts.push(code);
            return Promise.resolve();
          };
        }"#,
    );
    let press_in = |guest: u32| {
        page.evaluate_with(
            "(guest) => { window.__mockBrowser.emitPaneShortcut(guest, 'browser.inspect'); }",
            guest,
        );
    };
    let mark = mark(&page);
    expect(&mark).to_have_attribute("aria-pressed", "false");

    press_in(9999);
    expect(&mark).to_have_attribute("aria-pressed", "false");

    press_in(GUEST);
    expect(&mark).to_have_attribute("aria-pressed", "true");
    // If Mark waited for an answer of the page, a page that hangs could keep it from ending.
    assert_eq!(page.evaluate("() => window.__guestScripts"), json!([]));

    press_in(GUEST);
    expect(&mark).to_have_attribute("aria-pressed", "false");
}
