//! What the user types or pastes goes to the agent: letters that come at once in one message, a line break by Ctrl+Enter, a text and a
//! picture from the clipboard. And nothing is sent before there is a terminal.
use serde_json::{Value, json};

use crate::app::{WINDOW, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::one_agent::OneAgent;
use crate::page::{Open, Page, TERMINAL_TEXT};
use crate::runner::File;
use crate::terminal::{
    Setup, enable_bracketed_paste, launch_with_transient, open_command_terminal, open_transient,
};

pub const FILE: File = File::free(&[
    (
        "WriteBatcher - useTerminal IPC wiring > burst of characters produces one batched sessions.write call",
        burst_is_one_message,
    ),
    (
        "WriteBatcher - useTerminal IPC wiring > sessions.write is never called while sessionId is null (spawn pending)",
        nothing_without_a_terminal,
    ),
    (
        "WriteBatcher - useTerminal IPC wiring > Ctrl+Enter sends a single write via the clipboard onWrite batcher path",
        line_break,
    ),
    (
        "WriteBatcher - useTerminal IPC wiring > Ctrl+V with clipboard text pastes the text through to the PTY",
        pastes_text,
    ),
    (
        "WriteBatcher - useTerminal IPC wiring > Ctrl+V with a clipboard image pastes the bare path as one bracketed packet through the batcher",
        pastes_picture,
    ),
]);

const SESSION: &str = "sess-write-batcher-transient-1";

/// A Command Terminal whose terminal has the focus. `how` says no size.
#[track_caller]
fn open(how: Open) -> (Page, Locator) {
    let how = Open {
        size: Some(WINDOW),
        ..how
    };
    let setup = Setup::new(
        "proj-write-batcher-test",
        "Write Batcher Test Project",
        SESSION,
    );
    let page = launch_with_transient(&how, &setup);
    let window = open_transient(&page, SESSION);
    expect(&window).to_be_visible();
    window.locator(".xterm-helper-textarea").focus();
    (page, window)
}

/// What the page has sent to a terminal: the session and the text of each message.
#[track_caller]
fn sent(page: &Page) -> Vec<(String, String)> {
    page.read(
        "() => window.electronAPI.sessions.__writeCalls.map((call) => [call.sessionId, call.payload])",
        Value::Null,
    )
}

/// Waits until what was just asked of the page is drawn and nothing with an end moves any longer.
#[track_caller]
fn settle(page: &Page) {
    settle_frames(page, 2);
    let moving = || {
        page.evaluate(
            "() => document.getAnimations().filter((animation) => animation.playState === 'running'
              && animation.effect?.getComputedTiming().iterations !== Infinity).length",
        )
    };
    poll(moving).to_be(0);
    settle_frames(page, 2);
}

fn burst_is_one_message() {
    let (page, _) = open(Open::default());
    // The keyboard of a test sends each letter by itself, and the page would have time between two. So all of them come in one turn of it.
    page.evaluate(
        r#"() => {
          const input = document.querySelector('[data-testid="command-terminal-window"] .xterm-helper-textarea');
          for (const data of 'abcde') {
            input.dispatchEvent(new InputEvent('input', { data, inputType: 'insertText', bubbles: true }));
          }
        }"#,
    );
    poll(|| sent(&page).len())
        .timeout(3_000)
        .until(|count| *count > 0);
    let sent = sent(&page);
    let text: String = sent.iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(text, "abcde");
    assert_eq!(sent.len(), 1, "{sent:?}");
    for (session, _) in &sent {
        assert_eq!(session, SESSION);
    }
}

fn nothing_without_a_terminal() {
    // The core never says that the terminal has started. It has to be so before the app loads: if the page missed it, the case would
    // still pass.
    let page = OneAgent {
        without_session: true,
        after: "window.electronAPI.sessions.spawnTransient = () => new Promise(() => {});"
            .to_owned(),
        ..OneAgent::default()
    }
    .launch();
    open_command_terminal(&page);
    expect(&page.get_by_test_id("command-terminal-window")).to_be_visible();
    // Something would be sent as the window opens. Now it is open and nothing moves.
    settle(&page);
    assert_eq!(sent(&page).len(), 0);
}

/// Ctrl+Enter is no text of the clipboard, and goes another way than a paste.
fn line_break() {
    let (page, _) = open(Open::default());
    page.press("Control+Enter");
    poll(|| sent(&page).len()).timeout(3_000).to_be(1_usize);
    let (session, text) = &sent(&page)[0];
    assert_eq!(session, SESSION);
    assert_eq!(text, "\n");
}

fn pastes_text() {
    let (page, _) = open(Open {
        permissions: &["clipboard-read", "clipboard-write"],
        ..Open::default()
    });
    let pasted = "hello-from-clipboard-42";
    page.evaluate_with("(text) => navigator.clipboard.writeText(text)", pasted);
    page.press("Control+v");
    // Marks may stand around it, as the terminal has them on or off.
    let text = || -> String { sent(&page).into_iter().map(|(_, text)| text).collect() };
    poll(text)
        .timeout(3_000)
        .until(|text| text.contains(pasted));
}

/// A picture comes as the path of a file. The agent makes a picture of it again only when it comes in one piece, between the marks of a
/// paste, and with no words before it.
fn pastes_picture() {
    let (page, window) = open(Open {
        switches: TERMINAL_TEXT,
        ..Open::default()
    });
    let picture = "/tmp/kangentic-clipboard/pasted-image-test.png";
    // A clipboard without a text, whatever the browser would allow.
    page.evaluate_with(
        "(path) => {
          navigator.clipboard.readText = () => Promise.resolve('');
          window.electronAPI.clipboard.readImage = () => Promise.resolve(path);
        }",
        json!(picture),
    );
    enable_bracketed_paste(&page, &window, SESSION);
    page.evaluate("() => { window.electronAPI.sessions.__writeCalls.length = 0; }");

    page.press("Control+v");
    poll(|| sent(&page).len()).timeout(3_000).to_be(1_usize);
    let (session, text) = &sent(&page)[0];
    assert_eq!(session, SESSION);
    assert_eq!(*text, format!("\u{1b}[200~{picture}\u{1b}[201~"));
}
