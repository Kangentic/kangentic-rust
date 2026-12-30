//! When an agent sets the size of a page, a chip in the Browser pane says so. Without it the page has a width that nothing on the
//! screen explains, and the user has no way back to the size of the pane.
use serde_json::{Value, json};

use crate::browser_pane::{GUEST, calls, open, open_registered};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "browser pane viewport chip > is absent until an agent sets a viewport",
        absent_at_first,
    ),
    (
        "browser pane viewport chip > shows the MEASURED viewport on a push for this guest",
        shows_what_was_measured,
    ),
    (
        "browser pane viewport chip > shows in a pane that mounts after the size was set, with no push",
        shows_in_a_later_pane,
    ),
    (
        "browser pane viewport chip > replaces the zoom pill rather than sitting beside it",
        replaces_the_zoom,
    ),
    (
        "browser pane viewport chip > the chip is exactly as tall as the zoom pill it replaces",
        as_tall_as_the_zoom,
    ),
    (
        "browser pane viewport chip > ignores a push for a DIFFERENT guest",
        ignores_another_guest,
    ),
    (
        "browser pane viewport chip > reset invokes the clear for this guest and takes the chip away",
        reset,
    ),
    (
        "browser pane viewport chip > keeps the SAME guest across the chip appearing and disappearing",
        keeps_the_guest,
    ),
]);

const OTHER_GUEST: u32 = GUEST + 1;

/// The task with its pane open and a guest in it.
#[track_caller]
fn open_with_pane() -> Page {
    let page = open(&[]);
    open_registered(&page);
    page
}

fn chip(page: &Page) -> Locator {
    page.get_by_test_id("browser-viewport-chip")
}

fn zoom_pill(page: &Page) -> Locator {
    page.get_by_test_id("browser-zoom-pill")
}

/// Says that an agent gave the page of a guest this size, or took it back with `None`.
#[track_caller]
fn emit_size(page: &Page, guest: u32, size: Option<(u32, u32)>) {
    let size = size.map(|(width, height)| json!({ "width": width, "height": height }));
    page.evaluate_with(
        "([guest, size]) => {
          window.__mockBrowser.emitViewportOverride(guest, size && {
            mechanism: 'device-emulation', requested: size, measured: size, deviceScaleFactor: 0,
            appliedAt: new Date().toISOString(),
          });
        }",
        json!([guest, size]),
    );
}

/// The guest that the pane told the core of last.
#[track_caller]
fn last_registered(page: &Page) -> Value {
    page.evaluate(
        "() => window.__mockBrowser.getPaneCalls()
          .filter((call) => call.type === 'register').at(-1)?.input.webContentsId ?? null",
    )
}

fn absent_at_first() {
    let page = open_with_pane();
    expect(&chip(&page)).to_be_hidden();
}

fn shows_what_was_measured() {
    let page = open_with_pane();
    emit_size(&page, GUEST, Some((1264, 761)));
    let chip = chip(&page);
    expect(&chip).to_be_visible();
    expect(&chip).to_contain_text("1264");
    expect(&chip).to_contain_text("761");
}

fn shows_in_a_later_pane() {
    let page = open(&[]);
    // The agent asked for 1280 by 800. The chip has to say what the page got.
    page.evaluate_with(
        "(guest) => {
          window.__mockBrowser.seedViewportOverride(guest, {
            mechanism: 'device-emulation', requested: { width: 1280, height: 800 },
            measured: { width: 1264, height: 761 }, deviceScaleFactor: 0, appliedAt: new Date().toISOString(),
          });
        }",
        GUEST,
    );
    open_registered(&page);
    let chip = chip(&page);
    expect(&chip).to_be_visible();
    expect(&chip).to_contain_text("1264");
    expect(&chip).to_contain_text("761");
}

/// Both control the same thing: a zoom would change the size under the number on the chip.
fn replaces_the_zoom() {
    let page = open_with_pane();
    expect(&zoom_pill(&page)).to_be_visible();

    emit_size(&page, GUEST, Some((1920, 1080)));
    expect(&chip(&page)).to_be_visible();
    expect(&zoom_pill(&page)).to_be_hidden();

    emit_size(&page, GUEST, None);
    expect(&zoom_pill(&page)).to_be_visible();
}

/// The bar takes its height from the page. If the chip had another one, the page would change its size as the chip comes. In a window
/// of its own nothing else holds the bar at its height, so this compares the two and not the bar.
fn as_tall_as_the_zoom() {
    let page = open_with_pane();
    let pill = zoom_pill(&page);
    expect(&pill).to_be_visible();
    let pill_height = pill.bounding_box().height;

    emit_size(&page, GUEST, Some((1920, 1080)));
    let chip = chip(&page);
    expect(&chip).to_be_visible();
    let chip_height = chip.bounding_box().height;

    assert!(pill_height > 0.0, "the zoom is {pill_height} high");
    assert_eq!(chip_height, pill_height, "the chip has another height");
}

/// A chip that lit up at every push would pass all the others.
fn ignores_another_guest() {
    let page = open_with_pane();
    emit_size(&page, OTHER_GUEST, Some((1920, 1080)));
    expect(&chip(&page)).to_be_hidden();
}

fn reset() {
    let page = open_with_pane();
    emit_size(&page, GUEST, Some((1920, 1080)));
    expect(&chip(&page)).to_be_visible();

    page.get_by_test_id("browser-viewport-reset").click();
    poll(|| calls(&page, "viewport-clear")).until(|count| *count > 0);
    expect(&chip(&page)).to_be_hidden();
}

/// A guest that is made anew looks the same on the screen, but its page and what the agent holds of it are gone. Only its number
/// tells.
fn keeps_the_guest() {
    let page = open_with_pane();
    assert_eq!(last_registered(&page), GUEST);

    emit_size(&page, GUEST, Some((1920, 1080)));
    expect(&chip(&page)).to_be_visible();
    assert_eq!(last_registered(&page), GUEST);

    emit_size(&page, GUEST, None);
    expect(&chip(&page)).to_be_hidden();
    assert_eq!(last_registered(&page), GUEST);
    assert_eq!(calls(&page, "unregister"), 0);
}
