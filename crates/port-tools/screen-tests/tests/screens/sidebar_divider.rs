//! The divider between the list of projects and the board: what a drag of it does, and that a click on it does nothing.
//!
//! A click that lands on the thin line by accident must not fold the sidebar. Only the button in the panel folds it, or a drag past half
//! of its least width, which is 200 pixels. What the config has is compared, and hardly any pixel.
use serde_json::Value;

use crate::app::{WINDOW, open_app, settle_frames};
use crate::expect::{expect, poll};
use crate::gestures::sidebar_style_width;
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Sidebar resize divider > a plain click on the divider does not collapse the sidebar",
        plain_click,
    ),
    (
        "Sidebar resize divider > a sub-threshold \"dead drag\" is a no-op (no collapse, no resize)",
        dead_drag,
    ),
    (
        "Sidebar resize divider > dragging the divider past half the minimum folds it while the drag runs",
        folds,
    ),
    (
        "Sidebar resize divider > a drag that stops short of half the minimum holds the sidebar open at its narrowest",
        holds_at_narrowest,
    ),
    (
        "Sidebar resize divider > a normal drag still resizes the sidebar without collapsing",
        resizes,
    ),
    (
        "Sidebar resize divider > a dragged width survives opening a task window",
        survives_a_window,
    ),
]);

const PROJECT: &str = "divider-proj";
/// The width of an app that never saved one.
const DEFAULT_WIDTH: i32 = 224;

#[track_caller]
fn open() -> Page {
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let page = open_app(&how, &[include_str!("seeds/sidebar_divider.js")]);
    page.wait_for_selector("text=Kangentic", 15_000);
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(15_000);
    divider(&page).wait_attached(5_000);
    page
}

fn divider(page: &Page) -> Locator {
    page.get_by_test_id("sidebar-resize-handle")
}

/// What the core has saved, once all that the last input started is drawn. A fold that should not come has come by then.
#[track_caller]
fn config(page: &Page) -> Value {
    settle_frames(page, 2);
    page.evaluate("() => window.electronAPI.config.getGlobal()")
}

#[track_caller]
fn width(config: &Value) -> f64 {
    config["sidebar"]["width"]
        .as_f64()
        .expect("the config has a width")
}

#[track_caller]
fn center(page: &Page) -> (f64, f64) {
    let area = divider(page).bounding_box();
    // No claim of the case, so it is not counted.
    std::assert!(area.width > 0.0, "the divider has no width");
    area.middle()
}

/// Presses the divider and moves it so far to the right, without letting go.
#[track_caller]
fn press_and_move(page: &Page, by: f64, steps: u32) {
    let (x, y) = center(page);
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_move_in(x + by, y, steps);
}

#[track_caller]
fn expect_open(page: &Page, is_open: &str) {
    expect(&page.get_by_test_id("sidebar-area")).to_have_attribute("data-open", is_open);
}

fn plain_click() {
    let page = open();
    assert_eq!(config(&page)["sidebarVisible"], true);
    let (x, y) = center(&page);
    page.mouse_click(x, y);
    assert_eq!(config(&page)["sidebarVisible"], true);
}

fn dead_drag() {
    let page = open();
    assert_eq!(config(&page)["sidebarVisible"], true);
    // A drag begins after 5 pixels.
    press_and_move(&page, 2.0, 1);
    page.mouse_up();
    let after = config(&page);
    assert_eq!(after["sidebarVisible"], true);
    assert_eq!(after["sidebar"]["width"], DEFAULT_WIDTH);
}

fn folds() {
    let page = open();
    assert_eq!(config(&page)["sidebarVisible"], true);
    press_and_move(&page, -220.0, 10);
    // It folds before the button is up, so letting go keeps what the screen shows.
    expect_open(&page, "false");
    page.mouse_up();
    poll(|| config(&page)["sidebarVisible"].clone()).to_be(false);
}

fn holds_at_narrowest() {
    let page = open();
    // The pointer then asks for 124 pixels: less than the least width, and more than half of it.
    press_and_move(&page, -100.0, 10);
    expect_open(&page, "true");
    page.mouse_up();
    poll(|| config(&page)["sidebar"]["width"].clone()).to_be(200);
    assert_eq!(config(&page)["sidebarVisible"], true);
}

fn resizes() {
    let page = open();
    assert_eq!(config(&page)["sidebar"]["width"], DEFAULT_WIDTH);
    press_and_move(&page, 80.0, 10);
    page.mouse_up();
    let after = config(&page);
    assert_eq!(after["sidebarVisible"], true);
    assert!(width(&after) > f64::from(DEFAULT_WIDTH + 30));
}

/// A drag saves its width past the store of the page. Any later write of the config, such as that of an opened window, once brought the
/// old width back.
fn survives_a_window() {
    let page = open();
    press_and_move(&page, 80.0, 10);
    page.mouse_up();
    let dragged = width(&config(&page));
    assert!(dragged > f64::from(DEFAULT_WIDTH + 30));

    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .locator("text=Divider Task")
        .first()
        .click();
    page.get_by_test_id("task-detail-dialog")
        .wait_visible(5_000);
    let saved_windows = || {
        page.evaluate_with(
            "(project) => window.__zustandStores.config.getState().config
              .workspaceByProject?.[project]?.windows?.length ?? 0",
            PROJECT,
        )
    };
    poll(saved_windows).to_be(1);
    assert!((sidebar_style_width(&page) - dragged).abs() <= 1.0);
}
