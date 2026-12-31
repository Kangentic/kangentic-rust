//! Ctrl and Enter in a terminal is a new line for its agent. It must not send a picture of the Browser pane that stands beside it, which
//! only the field for a note does.
use serde_json::{Value, json};

use crate::agents::Desk;
use crate::expect::expect;
use crate::locator::Find;
use crate::runner::File;
use crate::sessions::wait_for_task_scrollback;
use crate::steps::{pause, set_timeout};

pub const FILE: File = File::free(&[(
    "BrowserPane + Terminal Ctrl+Enter regression guard > document-level Ctrl+Enter does NOT trigger browser send when browser pane is open",
    sends_no_picture,
)]);

fn sends_no_picture() {
    set_timeout(90_000);
    let desk = Desk::start("browser-ctrl-enter-pty", &["claude"], "default");
    let page = &desk.page;
    let title = "Ctrl and Enter";
    let task = desk.plan(title, "ctrl-enter document-level regression");
    wait_for_task_scrollback(page, &task, "MOCK_CLAUDE_SESSION:", 15_000);
    // With an address the pane is a page, and no empty state.
    page.evaluate_with(
        "({ task, url }) => window.electronAPI.browser.setTaskUrl(task, url)",
        json!({ "task": task, "url": "data:text/html,<h1>ctrl-enter-pty</h1>" }),
    );
    // By its id, because nothing tells the page of a move it asked for by a message. The board still draws the card in To Do.
    page.locator(&format!("[data-task-id=\"{task}\"]"))
        .locator(&format!("text={title}"))
        .first()
        .click();
    let window = page
        .locator("[data-testid=\"task-detail-dialog\"]")
        .having_text(title)
        .first();
    window.wait_visible(15_000);
    page.locator("[data-testid=\"browser-toggle\"]").click();
    let pane = page.locator("[data-testid=\"browser-pane\"]");
    pane.wait_visible(20_000);

    page.evaluate(
        "() => {
          window.__captureAndSendCalls = [];
          const original = window.electronAPI.browser.captureAndSend.bind(window.electronAPI.browser);
          window.electronAPI.browser.captureAndSend = async (...given) => {
            window.__captureAndSendCalls.push(given);
            return original(...given);
          };
        }",
    );
    // What a listener on the whole page hears when the keys are pressed in the terminal.
    page.evaluate(
        "() => {
          document.dispatchEvent(new KeyboardEvent('keydown', {
            key: 'Enter', code: 'Enter', ctrlKey: true, bubbles: true, cancelable: true,
          }));
        }",
    );
    // Nothing shows that nothing is sent, so this gives it half a second.
    pause(500);
    let calls: Vec<Value> = page.read("() => window.__captureAndSendCalls", Value::Null);
    assert!(calls.is_empty(), "{calls:?}");
    expect(&pane).to_be_visible();
    expect(&window).to_be_visible();
}
