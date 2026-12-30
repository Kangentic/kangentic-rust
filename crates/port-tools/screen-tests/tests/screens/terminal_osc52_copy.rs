//! An agent copies what the user marked in it by a sequence in its output, OSC 52. Without these the copy is lost, an agent can read the
//! clipboard, or an old copy comes back over what the user has there now.
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;

use crate::app::{WINDOW, mark_first_output};
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::{Open, Page};
use crate::runner::File;
use crate::terminal::{Setup, fire_session_data, launch_with_transient, open_command_terminal};

pub const FILE: File = File::free(&[
    (
        "terminal OSC 52 copy > an OSC 52 write reaches clipboard.writeText with the decoded text",
        write_is_copied,
    ),
    (
        "terminal OSC 52 copy > an OSC 52 read request is ignored (never writes the clipboard)",
        read_is_ignored,
    ),
    (
        "terminal OSC 52 copy > an OSC 52 sequence in replayed scrollback does not clobber the clipboard",
        old_copy_stays_away,
    ),
]);

const SESSION: &str = "sess-osc52-copy-1";

/// The sequence by which a program copies this text.
fn copying(text: &str) -> String {
    format!("\u{1b}]52;c;{}\u{7}", BASE64_STANDARD.encode(text))
}

#[track_caller]
fn launch() -> Page {
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let setup = Setup::new("proj-osc52-copy-test", "OSC 52 Copy Test Project", SESSION);
    launch_with_transient(&how, &setup)
}

/// Opens the Command Terminal and gives its terminal the keyboard.
#[track_caller]
fn open_terminal(page: &Page) {
    open_command_terminal(page);
    let window = page.get_by_test_id("command-terminal-window");
    expect(&window).to_be_visible();
    mark_first_output(page, SESSION);
    let input = window.locator(".xterm-helper-textarea");
    expect(&input.first()).timeout(8_000).to_be_attached();
    input.focus();
}

/// All that was copied, in its order.
#[track_caller]
fn copied(page: &Page) -> Vec<String> {
    page.read("() => window.electronAPI.clipboard.__writeTextCalls", ())
}

#[track_caller]
fn forget_copies(page: &Page) {
    page.evaluate("() => { window.electronAPI.clipboard.__writeTextCalls.length = 0; }");
}

/// Copies this text until it arrives. What comes while the terminal still loads is dropped, so it is sent with each look.
#[track_caller]
fn copy_until_it_arrives(page: &Page, text: &str) {
    poll(|| {
        fire_session_data(page, SESSION, &copying(text));
        copied(page).len()
    })
    .until(|count| *count > 0);
}

fn write_is_copied() {
    let page = launch();
    open_terminal(&page);
    forget_copies(&page);
    copy_until_it_arrives(&page, "copied-via-osc52");

    let mut copied = copied(&page);
    assert!(!copied.is_empty());
    copied.retain(|text| text != "copied-via-osc52");
    assert_eq!(copied, Vec::<String>::new());
}

fn read_is_ignored() {
    let page = launch();
    open_terminal(&page);
    copy_until_it_arrives(&page, "readiness-probe");
    // The first one may have been sent more than once. After this one no more of them can come.
    let copy_and_wait = |text: &str| {
        fire_session_data(&page, SESSION, &copying(text));
        poll(|| copied(&page)).until(|copied| copied.iter().any(|one| one == text));
    };
    copy_and_wait("before-the-read");

    // The program asks for the clipboard, and then copies. Once the copy is there, the question has been read, and it copied nothing.
    forget_copies(&page);
    fire_session_data(&page, SESSION, "\u{1b}]52;c;?\u{7}");
    copy_and_wait("after-the-read");
    assert_eq!(copied(&page), ["after-the-read"]);
}

fn old_copy_stays_away() {
    let page = launch();
    let earlier = format!("before-marker {} after-marker", copying("should-not-copy"));
    page.evaluate_with(
        "(earlier) => { window.electronAPI.sessions.getScrollback = async () => earlier; }",
        earlier,
    );
    forget_copies(&page);
    open_terminal(&page);

    // Once a new copy arrives, the terminal has shown all that was said before. An old copy would stand in the list by now.
    copy_until_it_arrives(&page, "live-after-replay");
    let copied = copied(&page);
    let has = |text: &str| copied.iter().any(|one| one == text);
    assert!(has("live-after-replay"), "{copied:?}");
    assert!(!has("should-not-copy"), "{copied:?}");
}
