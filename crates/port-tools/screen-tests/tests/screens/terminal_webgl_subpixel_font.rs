//! A settings file can ask for letters of one pixel. On the graphics card such a letter is no pixel wide, and the first `_` ends in an
//! error of the page. So the terminal never goes below 8 pixels. The field in Settings has a guard of its own, which these pass by.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::expect::poll;
use crate::page::{Open, Page, unexpected_errors};
use crate::runner::File;
use crate::terminal::{
    Setup, fire_session_data, launch_with_transient, open_transient, usual_window,
};

pub const FILE: File = File::free(&[
    (
        "a 1px terminal font is held at the floor and never builds a zero-width WebGL atlas",
        changed_while_open,
    ),
    (
        "a terminal constructed with a 1px configured font is held at the floor from its first frame",
        set_before_it_opens,
    ),
]);

const SESSION: &str = "sess-webgl-subpixel-font-1";

/// The columns of the terminal, and how many of its lines have text.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Grid {
    cols: u32,
    non_empty_lines: u32,
}

/// A Command Terminal that draws on the graphics card, where the fault would be.
#[track_caller]
fn open(project: &'static str, name: &'static str, font_size: Option<u32>) -> Page {
    let how = Open {
        // One pixel of a letter is one of the screen. Only then its width comes out as none.
        scale: Some(1.0),
        ..usual_window()
    };
    let setup = Setup {
        terminal_font_size: font_size,
        ..Setup::new(project, name, SESSION)
    };
    let page = launch_with_transient(&how, &setup);
    open_transient(&page, SESSION);
    poll(|| renderer(&page)).timeout(10_000).to_be("webgl");
    page
}

#[track_caller]
fn renderer(page: &Page) -> Value {
    page.evaluate_with(
        "(session) => window.__kangenticTerminalRenderers?.()[session]?.renderer ?? null",
        SESSION,
    )
}

/// Nothing in it while the terminal is not there.
#[track_caller]
fn grid(page: &Page) -> Grid {
    let grid: Option<Grid> = page.read(
        "(session) => window.__kangenticTerminalGrids?.().find((grid) => grid.sessionId === session) ?? null",
        SESSION,
    );
    grid.unwrap_or_default()
}

/// Puts `_` on the screen. What comes while the terminal still loads is dropped, so it is said again until it is there.
#[track_caller]
fn draw_underscores(page: &Page, words: &str) {
    let lines = || {
        fire_session_data(page, SESSION, words);
        grid(page).non_empty_lines
    };
    poll(lines)
        .timeout(10_000)
        .pauses(&[250])
        .until(|lines| *lines > 0);
}

#[track_caller]
fn set_font_size(page: &Page, size: u32) {
    page.evaluate_with(
        "async (terminal) => { await window.__zustandStores.config.getState().updateConfig({ terminal }); }",
        json!({ "fontSize": size }),
    );
}

/// The terminal draws its letters ahead whenever the page has nothing to do. The page takes up such work in the order it was asked for, so
/// this comes after it.
#[track_caller]
fn let_letters_be_drawn_ahead(page: &Page) {
    page.evaluate(
        "async () => {
          for (let turn = 0; turn < 5; turn += 1) {
            await new Promise((resolve) => requestAnimationFrame(() => requestIdleCallback(() => resolve())));
          }
        }",
    );
}

#[track_caller]
fn expect_no_errors() {
    let errors = unexpected_errors();
    assert!(errors.is_empty(), "{errors:?}");
}

fn changed_while_open() {
    let page = open(
        "proj-webgl-subpixel-font",
        "WebGL Subpixel Font Project",
        None,
    );
    draw_underscores(&page, "snake_case_name __init__\r\n");
    let usual = grid(&page).cols;
    assert!(usual > 0);

    set_font_size(&page, 1);
    poll(|| grid(&page).cols)
        .timeout(10_000)
        .until(|cols| *cols != usual);
    fire_session_data(&page, SESSION, "after_resize_underscores ___\r\n");
    let_letters_be_drawn_ahead(&page);

    // Letters of 8 pixels give 14/8 of the columns that the usual 14 have. With none of its width left a letter would leave the columns as
    // they were, and that is the lower bound. The upper one shows that the size is near 8 and not far below.
    poll(|| grid(&page).cols)
        .timeout(10_000)
        .until(|cols| *cols > usual);
    let floored = grid(&page).cols;
    assert!(
        f64::from(floored) < f64::from(usual) * 2.5,
        "{floored} columns, and {usual} before"
    );

    let mut of_the_canvas = unexpected_errors();
    of_the_canvas
        .retain(|error| error.contains("getImageData") || error.contains("source width is 0"));
    assert!(of_the_canvas.is_empty(), "{of_the_canvas:?}");
    expect_no_errors();
    assert_eq!(renderer(&page), "webgl");
}

/// A terminal that opens takes its size another way than one that is told a new one.
fn set_before_it_opens() {
    let page = open(
        "proj-webgl-subpixel-font-mount",
        "WebGL Subpixel Font Mount Project",
        Some(1),
    );
    draw_underscores(&page, "snake_case_name __init__ ___\r\n");
    let at_first = grid(&page).cols;
    let_letters_be_drawn_ahead(&page);
    expect_no_errors();
    assert_eq!(renderer(&page), "webgl");

    // The same terminal with letters of 14 pixels, to compare with.
    set_font_size(&page, 14);
    poll(|| grid(&page).cols)
        .timeout(10_000)
        .until(|cols| *cols < at_first);
    let usual = grid(&page).cols;
    assert!(usual > 0);
    let (at_first, usual) = (f64::from(at_first), f64::from(usual));
    assert!(at_first > usual * 1.4, "{at_first} columns, then {usual}");
    assert!(at_first < usual * 2.5, "{at_first} columns, then {usual}");
}
