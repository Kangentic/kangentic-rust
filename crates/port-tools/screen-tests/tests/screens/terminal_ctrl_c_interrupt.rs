//! Ctrl+C in a terminal stops the agent, and the app has to hear of it, or the card goes on to say that the agent works. With text
//! selected the same keys copy it, and must not stop anything.
use crate::app::WINDOW;
use crate::expect::{expect, poll};
use crate::locator::{Click, Find, Locator};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::terminal::{Setup, launch_with_transient, open_transient};

pub const FILE: File = File::free(&[
    (
        "terminal-clipboard: Ctrl+C with no selection notifies user interrupt > Ctrl+C with no selection calls notifyUserInterrupt with the session ID",
        interrupts_without_selection,
    ),
    (
        "terminal-clipboard: Ctrl+C with no selection notifies user interrupt > Ctrl+C with a text selection does NOT call notifyUserInterrupt (copy path)",
        copies_a_selection,
    ),
]);

const SESSION: &str = "session-interrupt";
const LINE: &str = "SELECT-THIS-LINE";

#[track_caller]
fn launch() -> Page {
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let setup = Setup::new("project-interrupt", "Ctrl+C Interrupt", SESSION);
    launch_with_transient(&how, &setup)
}

/// Opens a Command Terminal that has the keyboard, and gives its window.
#[track_caller]
fn open_terminal(page: &Page) -> Locator {
    let window = open_transient(page, SESSION);
    expect(&window).to_be_visible();
    window.locator(".xterm-helper-textarea").focus();
    window
}

/// The sessions that the app was told were interrupted.
#[track_caller]
fn interrupted(page: &Page) -> Vec<String> {
    page.read(
        "() => window.electronAPI.sessions.__notifyUserInterruptCalls",
        (),
    )
}

#[track_caller]
fn copied(page: &Page) -> Vec<String> {
    page.read("() => window.electronAPI.clipboard.__writeTextCalls", ())
}

fn interrupts_without_selection() {
    let page = launch();
    open_terminal(&page);
    page.press("Control+c");
    poll(|| interrupted(&page).len()).timeout(3_000).to_be(1);
    assert_eq!(interrupted(&page)[0], SESSION);
}

fn copies_a_selection() {
    let page = launch();
    page.evaluate_with(
        r"(line) => { window.electronAPI.sessions.getScrollback = async () => `${line}\r\n`; }",
        LINE,
    );
    let screen = open_terminal(&page).locator(".xterm-screen");

    // Three clicks select the first line. Ctrl+Shift+C copies and never interrupts, so it can be tried until the line is there.
    let copy_first_line = || {
        if screen.try_bounding_box().is_some() {
            screen.click_with(Click {
                count: 3,
                position: Some((20.0, 8.0)),
                force: true,
                ..Click::default()
            });
            page.press("Control+Shift+C");
        }
        copied(&page)
    };
    poll(copy_first_line)
        .timeout(8_000)
        .until(|copied| copied.iter().any(|text| text == LINE));

    page.evaluate(
        "() => {
          window.electronAPI.clipboard.__writeTextCalls.length = 0;
          window.electronAPI.sessions.__notifyUserInterruptCalls.length = 0;
        }",
    );
    page.press("Control+c");
    poll(|| copied(&page)).to_be([LINE]);

    // A click lets the selection go, and then the keys interrupt. That is later than the copy, so one call here is not from the copy.
    let (x, y) = screen.bounding_box().middle();
    page.mouse_click(x, y);
    page.press("Control+c");
    poll(|| interrupted(&page)).to_be([SESSION]);
    assert_eq!(copied(&page), [LINE]);
}
