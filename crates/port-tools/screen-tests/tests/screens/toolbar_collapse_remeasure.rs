//! The bar over the board hides the words of its buttons when it has no room for them. It has to work that out again when its buttons
//! change and its width does not, as from the board to the backlog. Else the search field there is squeezed until nobody can read it.
use serde_json::Value;

use crate::app::{WINDOW_FLOOR, open_app, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "Board toolbar re-measure > switching the view at a fixed width re-measures the row and picks the backlog's step",
    another_view_at_the_same_width,
)]);

/// Wide enough for all words of the bar.
const WIDE: (u32, u32) = (1600, 900);
/// What the search field has to keep. It is the only thing in the bar that gives way.
const SEARCH_FLOOR: f64 = 110.0;
/// How near the search for a width has to come.
const NEAR: u32 = 4;

#[track_caller]
fn open() -> Page {
    let how = Open {
        size: Some(WIDE),
        ..Open::default()
    };
    let page = open_app(&how, &[include_str!("seeds/toolbar_collapse_remeasure.js")]);
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(15_000);
    poll(|| page.evaluate("() => document.documentElement.lang")).to_be("en");
    // The count makes the bar wider, and it comes a moment later.
    expect(&page.get_by_test_id("view-toggle-backlog-count")).to_have_text("3");
    page
}

/// How much the bar has hidden: nothing at 0. `None` while there is no bar.
#[track_caller]
fn step(page: &Page) -> Option<u32> {
    let step: Option<String> = page.read(
        r#"() => document.querySelector('[data-testid="view-toggle"]')?.getAttribute('data-collapse-step') ?? null"#,
        Value::Null,
    );
    step?.parse().ok()
}

/// The step at this width of the window, once two looks agree. Right after the change the old one still stands there.
#[track_caller]
fn step_at(page: &Page, width: u32) -> u32 {
    page.set_viewport_size(width, WINDOW_FLOOR.1);
    let mut before = None;
    let has_settled = || {
        settle_frames(page, 2);
        let now = step(page);
        let is_same = now.is_some() && now == before;
        before = now;
        is_same
    };
    poll(has_settled).timeout(10_000).to_be(true);
    before.expect("the bar has a step")
}

#[track_caller]
fn row_width(page: &Page) -> f64 {
    page.read(
        r#"() => document.querySelector('[data-testid="view-toggle"]').getBoundingClientRect().width"#,
        Value::Null,
    )
}

/// The sidebar has a search field too, so this is the one inside the bar.
#[track_caller]
fn search_width(page: &Page) -> f64 {
    page.read(
        r#"() => {
          const input = document.querySelector('[data-testid="view-toggle"] input[type="text"]');
          return input ? Math.round(input.getBoundingClientRect().width) : 0;
        }"#,
        Value::Null,
    )
}

fn another_view_at_the_same_width() {
    set_timeout(45_000);
    let page = open();
    assert_eq!(step_at(&page, WIDE.0), 0, "something is hidden when wide");
    assert!(
        step_at(&page, WINDOW_FLOOR.0) > 0,
        "nothing is hidden in the smallest window"
    );

    // The narrowest window in which the board still shows all. It depends on the fonts, so it is looked for.
    let (mut too_narrow, mut width) = (WINDOW_FLOOR.0, WIDE.0);
    while width - too_narrow > NEAR {
        let middle = u32::midpoint(too_narrow, width);
        if step_at(&page, middle) == 0 {
            width = middle;
        } else {
            too_narrow = middle;
        }
    }
    let on_board = step_at(&page, width);
    assert_eq!(on_board, 0, "something is hidden at {width} pixels");
    let its_width = row_width(&page);
    let expect_same_width = || {
        let now = row_width(&page);
        assert!((now - its_width).abs() <= 1.0, "{its_width}, then {now}");
    };

    // The backlog has a button more, so it has to hide something here. No width has changed that could be the reason.
    page.get_by_test_id("view-toggle-backlog").click();
    page.get_by_test_id("backlog-view").wait_visible(10_000);
    expect_same_width();
    poll(|| step(&page)).until(|step| step.is_some_and(|step| step > on_board));
    poll(|| search_width(&page)).until(|width| *width >= SEARCH_FLOOR);
    expect_same_width();

    // And back.
    page.get_by_test_id("view-toggle-board").click();
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(10_000);
    poll(|| step(&page)).to_be(Some(on_board));
    expect_same_width();
}
