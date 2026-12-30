//! The user's own keys for Reset terminal reach the terminal that has the focus before it types them. So a broken screen is drawn
//! again, and the agent gets no letter it was not meant to get.
use serde_json::{Value, json};

use crate::app::{settle_frames, written_to_session};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Page, page_errors};
use crate::runner::File;
use crate::terminal::{
    Setup, fire_session_data, launch_with_transient, open_transient, usual_window,
};

pub const FILE: File = File::free(&[
    (
        "a bound combo resets the focused terminal, replays it, and types nothing",
        resets_and_replays,
    ),
    (
        "the combo does nothing while focus is outside the terminal",
        needs_the_focus,
    ),
    (
        "ships unbound, so the same keys go to the terminal",
        has_no_keys_at_first,
    ),
    (
        "a held key resets once and types nothing",
        held_key_resets_once,
    ),
    (
        "a rejected reset is swallowed: no page error and no replay",
        refusal_is_silent,
    ),
]);

const SESSION: &str = "sess-terminal-reset";
const KEYS: &str = "Alt+Shift+R";

/// A Command Terminal, with these keys for the reset or with none.
#[track_caller]
fn open(keys: Option<&str>) -> (Page, Locator) {
    let setup = Setup {
        hotkey_overrides: keys.map(|keys| json!({ "terminal.reset": keys })),
        ..Setup::new("proj-terminal-reset", "Terminal Reset Project", SESSION)
    };
    let page = launch_with_transient(&usual_window(), &setup);
    let window = open_transient(&page, SESSION);
    (page, window)
}

/// The sessions that were reset, in their order.
#[track_caller]
fn resets(page: &Page) -> Vec<String> {
    page.read(
        "() => window.electronAPI.sessions.__resetTerminalCalls",
        Value::Null,
    )
}

/// How often the terminal has asked for all that was said before.
#[track_caller]
fn replays(page: &Page) -> usize {
    page.read(
        "(session) => (window.__mockScrollbackCalls ?? []).filter((call) => call.sessionId === session).length",
        SESSION,
    )
}

#[track_caller]
fn resizes(page: &Page) -> usize {
    page.read(
        "() => window.electronAPI.sessions.__resizeCalls.length",
        Value::Null,
    )
}

/// Whether a text has the answer to `ESC[c`, such as `ESC[?1;2c`.
fn has_attributes_reply(text: &str) -> bool {
    text.split("\u{1b}[?").skip(1).any(|rest| {
        let after = rest.trim_start_matches(|one: char| one.is_ascii_digit() || one == ';');
        after.len() < rest.len() && after.starts_with('c')
    })
}

/// Waits until the terminal has loaded, and has taken the focus as it does then. A terminal always answers when it is asked what it is,
/// but only once it has loaded. What is asked before is dropped, so it is asked again. The focus comes a frame later. Without this it
/// could come after a test has taken it away.
#[track_caller]
fn settle_first_focus(page: &Page) {
    let has_answered = || {
        fire_session_data(page, SESSION, "\u{1b}[c");
        has_attributes_reply(&written_to_session(page, SESSION))
    };
    poll(has_answered)
        .timeout(10_000)
        .pauses(&[250])
        .to_be(true);
    settle_frames(page, 2);
}

/// Waits until the terminal has told all its first sizes. Each goes out a moment after it is known, so the count stands still for longer.
#[track_caller]
fn settle_first_sizes(page: &Page) {
    let mut before = None;
    let stands_still = || {
        let count = resizes(page);
        let is_same = count > 0 && before == Some(count);
        before = Some(count);
        is_same
    };
    poll(stands_still)
        .timeout(10_000)
        .pauses(&[500])
        .to_be(true);
}

/// Gives the terminal the focus.
#[track_caller]
fn focus(window: &Locator) -> Locator {
    let input = window.locator(".xterm-helper-textarea").first();
    input.focus();
    expect(&input).to_be_focused();
    input
}

#[track_caller]
fn expect_no_veil(page: &Page) {
    expect(&page.get_by_test_id("terminal-replay-veil")).to_have_count(0);
}

fn resets_and_replays() {
    let (page, window) = open(Some(KEYS));
    let input = focus(&window);
    expect_no_veil(&page);
    settle_first_sizes(&page);
    let replays_before = replays(&page);
    let resizes_before = resizes(&page);
    let written_before = written_to_session(&page, SESSION);

    page.press(KEYS);
    poll(|| resets(&page)).to_be([SESSION]);
    poll(|| replays(&page)).until(|count| *count > replays_before);
    assert_eq!(written_to_session(&page, SESSION), written_before);
    expect(&input).to_be_focused();

    // It is drawn again in the size that it has.
    expect_no_veil(&page);
    assert_eq!(resizes(&page), resizes_before);
}

fn needs_the_focus() {
    let (page, window) = open(Some(KEYS));
    settle_first_focus(&page);
    let input = focus(&window);
    input.blur();
    expect(&input).not().to_be_focused();
    page.press(KEYS);

    // The same press with the focus back. There is one reset, and it is this one.
    focus(&window);
    page.press(KEYS);
    poll(|| resets(&page)).to_be([SESSION]);
}

fn has_no_keys_at_first() {
    let (page, window) = open(None);
    focus(&window);
    page.press(KEYS);
    // The agent got the key, so nothing has taken it. Only the letter, because macOS has no Alt before it.
    poll(|| written_to_session(&page, SESSION)).until(|written| written.contains('R'));
    let resets = resets(&page);
    assert!(resets.is_empty(), "{resets:?}");
}

fn held_key_resets_once() {
    let (page, window) = open(Some(KEYS));
    focus(&window);
    expect_no_veil(&page);
    let written_before = written_to_session(&page, SESSION);

    page.key_down("Alt");
    page.key_down("Shift");
    // Each one after the first says that the key is held.
    for _ in 0..3 {
        page.key_down("R");
    }
    page.key_up("R");
    page.key_up("Shift");
    page.key_up("Alt");

    poll(|| resets(&page)).to_be([SESSION]);
    // The others must not go on to the agent as letters.
    assert_eq!(written_to_session(&page, SESSION), written_before);
    assert_eq!(resets(&page), [SESSION]);
}

fn refusal_is_silent() {
    let (page, window) = open(Some(KEYS));
    focus(&window);
    expect_no_veil(&page);
    let replays_before = replays(&page);
    let set_refusal = |is_refused: bool| {
        page.evaluate_with(
            "(isRefused) => { window.__mockResetTerminalReject = isRefused; }",
            is_refused,
        );
    };

    set_refusal(true);
    page.press(KEYS);
    poll(|| resets(&page)).to_be([SESSION]);

    // One that works comes after it. The terminal is drawn again once, so the refused one did not do it.
    set_refusal(false);
    page.press(KEYS);
    poll(|| resets(&page)).to_be([SESSION; 2]);
    poll(|| replays(&page)).until(|count| *count > replays_before);
    expect_no_veil(&page);
    assert_eq!(replays(&page), replays_before + 1);
    let errors = page_errors();
    assert!(errors.is_empty(), "{errors:?}");
}
