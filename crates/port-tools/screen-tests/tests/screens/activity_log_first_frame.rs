//! The Activity tab opens at its last event. It is there all the time and only hidden, so its list learns its height when the tab is
//! chosen. Done too late, the user sees the oldest events first and then a jump to the end.
use serde::Deserialize;

use crate::app::{WINDOW, open_app};
use crate::expect::expect;
use crate::locator::Find;
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "an Activity tab activated after being hidden paints at its last event on the first frame",
    first_frame,
)]);

/// What the first frame with the list shows.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Reading {
    scroll_height: f64,
    client_height: f64,
    scroll_top: f64,
    last_row_rendered: bool,
    last_row_in_view: bool,
}

/// A project with one task, whose agent has 300 events. That is far more than fit.
#[track_caller]
fn open() -> Page {
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let page = open_app(&how, &[include_str!("seeds/activity_log_first_frame.js")]);
    page.locator(r#"[data-swimlane-name="Planning"]"#)
        .wait_visible(15_000);
    page
}

fn first_frame() {
    let page = open();
    expect(&page.get_by_test_id("terminal-activity-tab"))
        .timeout(10_000)
        .to_be_visible();
    // The list is there, and an element around it that is not shown leaves it without a box.
    let is_mounted_and_hidden = page.evaluate(
        r#"() => {
          const list = document.querySelector('[data-testid="activity-log-list"]');
          return list !== null && list.getClientRects().length === 0;
        }"#,
    );
    assert_eq!(
        is_mounted_and_hidden, true,
        "the Activity list must be mounted and hidden before activation"
    );

    // The click, one frame and the look are one function. A later look would see the end of the list also after a jump. What waits for
    // a frame runs before that frame is painted, so this is what the first one shows.
    let reading: Reading = page.read(
        r#"async () => {
          const button = document.querySelector('[data-testid="terminal-activity-tab"]');
          if (!button) throw new Error('no Activity tab button');
          button.click();
          await new Promise((resolve) => requestAnimationFrame(() => resolve()));
          const list = document.querySelector('[data-testid="activity-log-list"]');
          if (!(list instanceof HTMLElement)) throw new Error('no Activity list after activation');
          const area = list.getBoundingClientRect();
          const rows = Array.from(list.querySelectorAll('[data-index]'));
          const lastRow = rows.find((row) => row.textContent?.includes('evt-299'));
          const row = lastRow ? lastRow.getBoundingClientRect() : null;
          return {
            scrollHeight: list.scrollHeight,
            clientHeight: list.clientHeight,
            scrollTop: list.scrollTop,
            lastRowRendered: lastRow !== undefined,
            lastRowInView: row !== null && row.top >= area.top - 1 && row.bottom <= area.bottom + 1,
          };
        }"#,
        (),
    );
    assert!(
        reading.last_row_rendered,
        "row evt-299 must be rendered on the first frame: {reading:?}"
    );
    assert!(
        reading.last_row_in_view,
        "row evt-299 must be in view on the first frame: {reading:?}"
    );
    assert!(
        reading.scroll_top >= reading.scroll_height - reading.client_height - 2.0,
        "first frame must already be at the end: {reading:?}"
    );
    assert!(
        reading.scroll_height > reading.client_height + 500.0,
        "a list that hardly scrolls proves nothing: {reading:?}"
    );
}
