//! Steps for a click beside a window of a task, which closes it.
use serde_json::json;

use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::Page;

/// The kind of an event, where it is, and the id of the pointer.
pub type Event = (&'static str, i32, i32, i32);
pub const DOWN: Event = ("pointerdown", 200, 700, 1);
pub const UP: Event = ("pointerup", 200, 700, 1);

pub fn windows(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

/// Opens the window of a task by its card.
#[track_caller]
pub fn open_window(page: &Page, title: &str) {
    page.locator(&format!("text={title}")).first().click();
    windows(page).first().wait_visible(5_000);
}

#[track_caller]
pub fn poll_windows(page: &Page, count: usize) {
    poll(|| windows(page).count())
        .timeout(3_000)
        .pauses(&[100, 150, 200, 300])
        .to_be(count);
}

/// Sends events to the first such element. A real mouse would hit whatever lies there at this size of the window.
#[track_caller]
pub fn send(page: &Page, selector: &str, events: &[Event]) {
    page.locator(selector).first().wait_visible(3_000);
    page.evaluate_with(
        "({ selector, events }) => {
          const element = document.querySelector(selector);
          for (const [kind, clientX, clientY, pointerId] of events) {
            const Kind = kind.startsWith('pointer') ? PointerEvent : MouseEvent;
            element.dispatchEvent(new Kind(kind, {
              bubbles: true, cancelable: true, button: 0, buttons: kind === 'pointerup' ? 0 : 1, pointerId, clientX, clientY,
            }));
          }
        }",
        json!({ "selector": selector, "events": events }),
    );
}

/// A click that does not move.
#[track_caller]
pub fn clean_click(page: &Page, selector: &str) {
    send(page, selector, &[DOWN, UP]);
}

/// So many windows are open and stay so. A window that closes looks open while its animation plays, so a look right after a click
/// says nothing. This opens another window and closes it on purpose. That one starts later, so once it is gone, a wrong close of
/// the first ones is over too.
#[track_caller]
pub fn expect_still_open(page: &Page, count: usize, later: &str) {
    let all = windows(page);
    expect(&all).to_have_count(count);
    // The mark is on the element itself, so a window that was made anew has none.
    all.evaluate_all(
        "(all) => {
          all.forEach((one, place) => one.setAttribute('data-kept', place));
          return true;
        }",
    );
    open_window(page, later);
    expect(&all).to_have_count(count + 1);
    page.press("Control+Shift+W");
    expect(&all).to_have_count(count);
    for place in 0..count {
        let kept = page.locator(&format!("[data-kept=\"{place}\"]"));
        assert!(kept.is_visible(), "window {place} did not stay open");
    }
}
