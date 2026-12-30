//! The row of tabs of a completed task in German, whose names need more room than a narrow window has. The row has to scroll inside its
//! place, and a chosen tab has to come into view. In English the names fit, so that they do not shows that the page speaks German.
//!
//! All places are compared with each other, with one pixel for the rounding on other computers.
use serde::Deserialize;
use serde_json::json;

use crate::app::{WINDOW, open_app, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Completed task tab row in German > at a narrow window the tab row scrolls inside its padding instead of spilling out",
        scrolls_in_its_place,
    ),
    (
        "Completed task tab row in German > a tab chosen at either end of the narrow row is scrolled fully into view",
        chosen_tab_comes_into_view,
    ),
]);

const TOLERANCE: f64 = 1.0;
/// So much too long the names have to be. The row starts to scroll when it is more than a pixel.
const TOO_LONG: f64 = 4.0;
/// The widths to try, from the smallest that the app allows. The narrower ones are for a computer whose letters are so narrow that the
/// names fit there.
const WIDEST: u32 = 900;
const NARROWEST: u32 = 700;
const STEP: usize = 20;

const FIRST: &str = "completed-task-tabs-summary";
const LAST: &str = "completed-task-tabs-description";

/// From where to where something goes, from left to right.
#[derive(Deserialize)]
struct Span {
    left: f64,
    right: f64,
}

/// Where all is, read at one moment.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    /// `true` when the names have no room, and `false` when they have.
    has_no_room: Option<String>,
    overflow: String,
    client_width: f64,
    scroll_width: f64,
    scrolled: f64,
    list: Span,
    /// The room inside the padding of the row.
    room: Span,
    first: Span,
    last: Span,
}

impl Row {
    /// How much longer all names are than the room for them. To scroll the row does not change it.
    fn too_long(&self) -> f64 {
        (self.last.right - self.first.left) - (self.room.right - self.room.left)
    }

    /// How far a tab is outside of the room, on the side where it is worse.
    fn outside(&self, tab: &Span) -> f64 {
        (self.room.left - tab.left).max(tab.right - self.room.right)
    }
}

struct App {
    page: Page,
}

impl App {
    /// Opens at full width, because a narrow board folds the list of Done away.
    #[track_caller]
    fn open() -> Self {
        let how = Open {
            size: Some(WINDOW),
            ..Open::default()
        };
        let page = open_app(&how, &[include_str!("seeds/completed_task_tabs_scroll.js")]);
        poll(|| page.evaluate("() => document.documentElement.lang")).to_be("de");
        page.locator(r#"[data-swimlane-name="Done"]"#)
            .wait_visible(15_000);
        page.locator(r#"[data-task-id="task-tabs-scroll"]"#).click();
        expect(&page.get_by_test_id("completed-task-view")).to_be_visible();
        Self { page }
    }

    #[track_caller]
    fn row(&self) -> Row {
        self.page.read(
            r#"([first, last]) => {
              const find = (id) => document.querySelector(`[data-testid="${id}"]`);
              const span = (element) => {
                const { left, right } = element.getBoundingClientRect();
                return { left, right };
              };
              const row = find('completed-task-tabs');
              const list = row.querySelector('[role="tablist"]');
              const around = span(row);
              const style = getComputedStyle(row);
              return {
                hasNoRoom: list.getAttribute('data-fit-icons-only'),
                overflow: getComputedStyle(list).overflowX,
                clientWidth: list.clientWidth,
                scrollWidth: list.scrollWidth,
                scrolled: list.scrollLeft,
                list: span(list),
                room: {
                  left: around.left + (parseFloat(style.paddingLeft) || 0),
                  right: around.right - (parseFloat(style.paddingRight) || 0),
                },
                first: span(find(first)),
                last: span(find(last)),
              };
            }"#,
            [FIRST, LAST],
        )
    }

    /// Waits until the row has the same width twice, two frames apart. The window of the task moves to its new size.
    #[track_caller]
    fn wait_until_still(&self) {
        let row = self.page.get_by_test_id("completed-task-tabs");
        let mut before = None;
        let is_still = || {
            settle_frames(&self.page, 2);
            let width = row
                .evaluate("(row) => row.getBoundingClientRect().width")
                .as_f64();
            let is_same = width == before;
            before = width;
            is_same
        };
        poll(is_still).timeout(10_000).to_be(true);
    }

    /// Makes the window narrower until the names have no room, and says how wide it is then.
    #[track_caller]
    fn make_too_narrow(&self) -> u32 {
        for width in (NARROWEST..=WIDEST).rev().step_by(STEP) {
            self.page.set_viewport_size(width, 700);
            self.wait_until_still();
            if self.row().too_long() >= TOO_LONG {
                return width;
            }
        }
        panic!("the names fit in every window from {WIDEST} down to {NARROWEST} pixels");
    }

    /// Chooses a tab without the mouse and without the keyboard. Both would scroll to it by themselves, and here the row has to do it.
    #[track_caller]
    fn choose(&self, tab: &str) {
        let tab = self.page.get_by_test_id(tab);
        tab.dispatch_event("click", &json!({}));
        expect(&tab).to_have_attribute("aria-selected", "true");
    }
}

fn scrolls_in_its_place() {
    let app = App::open();
    // In a wide window the names have room, so what comes next is because of the narrow one.
    let wide = app.row();
    assert_ne!(wide.has_no_room.as_deref(), Some("true"));
    assert!(wide.too_long() <= TOLERANCE, "{}", wide.too_long());

    let width = app.make_too_narrow();
    let list = app
        .page
        .get_by_test_id("completed-task-tabs")
        .locator(r#"[role="tablist"]"#);
    expect(&list).to_have_attribute("data-fit-icons-only", "true");

    let narrow = app.row();
    assert!(
        ["auto", "scroll"].contains(&narrow.overflow.as_str()),
        "{} at {width} pixels",
        narrow.overflow
    );
    assert!(
        narrow.scroll_width - narrow.client_width > TOLERANCE,
        "nothing to scroll at {width} pixels"
    );
    // A row that does not scroll gets as long as its tabs, and goes over its padding.
    assert!(
        narrow.list.right <= narrow.room.right + TOLERANCE,
        "it ends at {} and its room at {}",
        narrow.list.right,
        narrow.room.right
    );
}

fn chosen_tab_comes_into_view() {
    let app = App::open();
    app.make_too_narrow();

    // The first tab is chosen, so the row is at its start and the last one is cut off.
    let start = app.row();
    assert!(start.scrolled <= TOLERANCE, "{}", start.scrolled);
    assert!(
        start.outside(&start.last) > TOLERANCE,
        "the last tab is not cut off"
    );

    app.choose(LAST);
    let last_outside = || {
        let row = app.row();
        row.outside(&row.last)
    };
    poll(last_outside).until(|outside| *outside <= TOLERANCE);
    assert!(app.row().scrolled > TOLERANCE);

    app.choose(FIRST);
    let first_outside = || {
        let row = app.row();
        row.outside(&row.first)
    };
    poll(first_outside).until(|outside| *outside <= TOLERANCE);
}
