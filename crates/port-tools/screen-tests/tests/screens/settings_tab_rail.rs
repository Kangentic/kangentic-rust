//! The list of tabs in the settings. It is as wide as its longest name, so no name wraps in any language, and the cards beside it keep
//! the width they are drawn for. All sizes are held against each other and never against those of a font.
use serde::Deserialize;
use serde_json::Value;

use crate::app::{WINDOW_FLOOR, create_project, fill, launch_seeded, run_id};
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Settings tab rail > no tab name wraps (en), and the content column keeps its width",
        in_english,
    ),
    (
        "Settings tab rail > no tab name wraps (ru), and the content column keeps its width",
        in_russian,
    ),
    (
        "Settings tab rail > no tab name wraps (de), and the content column keeps its width",
        in_german,
    ),
]);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Places {
    /// The tabs whose name takes more than one line.
    wrapped: Vec<String>,
    list_width: f64,
    content_width: f64,
    panel_left: f64,
    panel_right: f64,
    panel_bottom: f64,
    app_rail_right: f64,
    status_bar_top: f64,
    window_width: f64,
}

#[track_caller]
fn places(page: &Page) -> Places {
    page.read(
        r#"() => {
          const find = (id) => document.querySelector(`[data-testid="${id}"]`);
          const box = (id) => find(id).getBoundingClientRect();
          const names = [...find('settings-tab-list').querySelectorAll('[data-testid^="settings-tab-"]')].map((tab) => ({
            tab: tab.dataset.testid,
            height: tab.querySelector('span span').getBoundingClientRect().height,
          }));
          const oneLine = Math.min(...names.map((name) => name.height));
          const panel = box('settings-panel');
          return {
            wrapped: names.filter((name) => Math.round(name.height / oneLine) > 1).map((name) => name.tab),
            listWidth: box('settings-tab-list').width,
            contentWidth: box('settings-content').width,
            panelLeft: panel.left,
            panelRight: panel.right,
            panelBottom: panel.bottom,
            appRailRight: box('app-rail').right,
            statusBarTop: box('app-status-bar').top,
            windowWidth: innerWidth,
          };
        }"#,
        Value::Null,
    )
}

#[track_caller]
fn assert_no_name_wraps(places: &Places) {
    assert!(places.wrapped.is_empty(), "{:?} wrap", places.wrapped);
}

/// The panel slides out from the rail of the app, and comes to rest 8 pixels beside it.
#[track_caller]
fn wait_for_rest(page: &Page) {
    poll(|| {
        page.read::<f64>(
            r#"() => {
              const box = (id) => document.querySelector(`[data-testid="${id}"]`).getBoundingClientRect();
              return Math.abs(box('settings-panel').left - (box('app-rail').right + 8));
            }"#,
            Value::Null,
        )
    })
    .timeout(5_000)
    .until(|distance| *distance < 1.0);
}

/// Opens the settings in this language, and looks at what holds in each.
#[track_caller]
fn open_in(locale: &str) -> (Page, Places) {
    let page = launch_seeded(&fill(
        include_str!("seeds/settings_tab_rail.js"),
        &[("LOCALE", locale)],
    ));
    poll(|| page.evaluate("() => document.documentElement.lang")).to_be(locale);
    create_project(&page, &format!("settings-rail-{}", run_id()));
    page.get_by_test_id("settings-button").click();
    page.get_by_test_id("settings-panel").wait_visible(5_000);
    wait_for_rest(&page);

    let places = places(&page);
    assert_no_name_wraps(&places);
    // Each description is written for one line in this width. A scrollbar takes room on some systems.
    let width = places.content_width;
    assert!(width > 520.0, "the cards have {width}");
    assert!(width < 548.0, "the cards have {width}");
    assert!(
        places.panel_right <= places.window_width + 1.0,
        "the panel ends at {}",
        places.panel_right
    );
    (page, places)
}

fn in_english() {
    let (page, before) = open_in("en");
    let search = page.get_by_test_id("settings-search");

    // A search puts a number beside each tab, and nothing moves for it.
    search.fill("a");
    let numbers = page.locator(r#"[data-testid^="settings-search-count-"]"#);
    expect(&numbers.first()).to_be_visible();
    let during = places(&page);
    let wider = (during.list_width - before.list_width).abs();
    assert!(wider < 1.0, "the list changed by {wider}");
    let moved = (during.panel_left - before.panel_left).abs();
    assert!(moved < 1.0, "the panel moved by {moved}");
    assert_no_name_wraps(&during);

    // All tabs fit into a window as large as a 2560x1440 screen, less the bar of Windows. The tabs of a project make the list its
    // longest, and the status bar its room the smallest.
    search.fill("");
    page.set_viewport_size(2560, 1392);
    wait_for_rest(&page);
    expect(&page.get_by_test_id("settings-tab-general")).to_be_visible();
    expect(&page.get_by_test_id("app-status-bar")).to_be_visible();
    let list = page
        .get_by_test_id("settings-tab-list")
        .evaluate("(list) => [list.scrollHeight, list.clientHeight]");
    let [height, room]: [i64; 2] = serde_json::from_value(list).expect("two heights");
    // Both are whole numbers and depend on no font. One pixel too much was a fault once, so nothing is allowed on top.
    assert!(
        height <= room,
        "the list is {height} high and has {room}. Make room for the new tab, and allow no pixel here"
    );
}

/// The longest names. The smallest window holds the panel too, between the rail and the status bar.
fn in_russian() {
    let (page, _) = open_in("ru");
    page.set_viewport_size(WINDOW_FLOOR.0, WINDOW_FLOOR.1);
    wait_for_rest(&page);
    let places = places(&page);
    assert!(
        places.panel_left > places.app_rail_right,
        "the panel starts at {}, on the rail",
        places.panel_left
    );
    assert!(
        places.panel_right <= places.window_width - 7.0,
        "the panel ends at {}",
        places.panel_right
    );
    assert!(
        places.panel_bottom < places.status_bar_top,
        "the panel ends at {}, on the status bar",
        places.panel_bottom
    );
    let width = places.content_width;
    assert!(width > 520.0, "the cards have {width}");
    assert_no_name_wraps(&places);
}

fn in_german() {
    open_in("de");
}
