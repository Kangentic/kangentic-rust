//! Escape closes a window of its own, but not while something in it has a better use for the key.
//!
//! The frame is the same around each kind of window. The statistics are the cheapest one to open, because the address alone names them.
//! No real window closes here. The mock writes down that the page asked for it.
use serde_json::Value;

use crate::app::{mock_page, settle_frames};
use crate::expect::poll;
use crate::locator::Find;
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::from_script;

pub const FILE: File = File::free(&[
    (
        "PopOutWindowFrame: Escape-to-close guard chain > a bare Escape (no guard condition present) closes the window",
        bare_escape,
    ),
    (
        "PopOutWindowFrame: Escape-to-close guard chain > Escape is ignored while a text input is focused (in-progress edit owns it)",
        focused_input,
    ),
    (
        "PopOutWindowFrame: Escape-to-close guard chain > Escape is ignored while a dismissable layer (dialog/menu/popover) is open",
        open_layer,
    ),
    (
        "PopOutWindowFrame: Escape-to-close guard chain > Escape is ignored while a window-layer-root host has a mounted DOM window",
        window_inside,
    ),
    (
        "PopOutWindowFrame: Escape-to-close guard chain > Escape still closes when a window-layer-root host is present but empty",
        empty_host,
    ),
    (
        "PopOutWindowFrame: Escape-to-close guard chain > Escape is ignored when it originates inside a Monaco find widget (.find-widget)",
        find_widget,
    ),
    (
        "PopOutWindowFrame: Escape-to-close guard chain > Escape is ignored once a higher-priority capture-phase handler calls preventDefault",
        prevented_before,
    ),
]);

#[track_caller]
pub(super) fn open_statistics_window() -> Page {
    let how = Open {
        size: Some((1280, 800)),
        ..Open::default()
    };
    let page = mock_page(&how, &[], &[]);
    let port = from_script("PLAYWRIGHT_VITE_PORT");
    page.goto(&format!("http://localhost:{port}#stats"));
    // The frame gives the page its title, and starts to listen for Escape at the same time.
    page.wait_for_function(
        "() => document.title === 'Usage Statistics'",
        Value::Null,
        15_000,
    );
    page.get_by_test_id("popout-close").wait_visible(5_000);
    page.evaluate("() => { window.__mockWindowControls.reset(); }");
    page
}

#[track_caller]
pub(super) fn window_calls(page: &Page) -> Vec<String> {
    page.read("() => window.__mockWindowControls.getCalls()", Value::Null)
}

/// Takes away what a case put into the page.
#[track_caller]
fn remove(page: &Page, id: &str) {
    page.evaluate_with(
        "(id) => { document.querySelector(`[data-testid=\"${id}\"]`)?.remove(); }",
        id,
    );
}

/// A press that did nothing shows only beside one that does something. So nothing is in the way any more, Escape is pressed again, and in all
/// there is one close.
#[track_caller]
fn expect_one_close_after_a_later_escape(page: &Page) {
    page.press("Escape");
    poll(|| window_calls(page)).to_be(["close"]);
    settle_frames(page, 2);
    assert_eq!(window_calls(page), ["close"]);
}

fn bare_escape() {
    let page = open_statistics_window();
    page.press("Escape");
    poll(|| window_calls(&page)).to_be(["close"]);
}

/// Escape does nothing while this element is in the page. `prepare` gets the element. The proof takes some test ids away by their letters,
/// so each case keeps the id it had.
#[track_caller]
fn expect_kept_open_by(kind: &str, id: &str, prepare: &str) {
    let page = open_statistics_window();
    page.evaluate_with(
        &format!(
            "([kind, id]) => {{
              const element = document.createElement(kind);
              element.setAttribute('data-testid', id);
              document.body.appendChild(element);
              {prepare}
            }}"
        ),
        [kind, id],
    );
    page.press("Escape");
    remove(&page, id);
    expect_one_close_after_a_later_escape(&page);
}

fn focused_input() {
    expect_kept_open_by("input", "escape-guard-input", "element.focus();");
}

fn open_layer() {
    expect_kept_open_by(
        "div",
        "escape-guard-layer",
        "element.setAttribute('data-dismissable-layer', '');",
    );
}

fn window_inside() {
    expect_kept_open_by(
        "div",
        "escape-guard-host",
        "element.setAttribute('data-window-layer-root', '');
         element.appendChild(document.createElement('div'));",
    );
}

fn empty_host() {
    let page = open_statistics_window();
    page.evaluate(
        "() => {
          const host = document.createElement('div');
          host.setAttribute('data-window-layer-root', '');
          host.setAttribute('data-testid', 'escape-guard-empty-host');
          document.body.appendChild(host);
        }",
    );
    page.press("Escape");
    poll(|| window_calls(&page)).to_be(["close"]);
}

/// The key has to come from inside the search field of the editor, so it is sent there. The keyboard would send it to the page.
fn find_widget() {
    let page = open_statistics_window();
    page.evaluate(
        "() => {
          const widget = document.createElement('div');
          widget.className = 'find-widget';
          widget.setAttribute('data-testid', 'escape-guard-find-widget');
          const inner = document.createElement('span');
          widget.appendChild(inner);
          document.body.appendChild(widget);
          inner.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
        }",
    );
    remove(&page, "escape-guard-find-widget");
    expect_one_close_after_a_later_escape(&page);
}

/// Whoever cancels a drag or an inspection with Escape hears the key before the frame does, and keeps it.
fn prevented_before() {
    let page = open_statistics_window();
    page.evaluate(
        "() => {
          window.__escapeGuardHandler = (event) => {
            if (event.key === 'Escape') event.preventDefault();
          };
          window.addEventListener('keydown', window.__escapeGuardHandler, { capture: true });
        }",
    );
    page.press("Escape");
    page.evaluate(
        "() => {
          window.removeEventListener('keydown', window.__escapeGuardHandler, { capture: true });
          delete window.__escapeGuardHandler;
        }",
    );
    expect_one_close_after_a_later_escape(&page);
}
