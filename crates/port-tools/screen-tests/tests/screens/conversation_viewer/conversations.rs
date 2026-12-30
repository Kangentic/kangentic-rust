//! The window of a conversation, for all files that look at it: a board with conversations, and the ways to ask for one.
use serde_json::{Value, json};

use crate::expect::poll;
use crate::locator::{Find, Locator};
use crate::one_agent::OneAgent;
use crate::page::Page;

/// Lets a test read what the app has copied.
pub const CLIPBOARD: &[&str] = &["clipboard-read", "clipboard-write"];

/// The board with one task that has no agent any more, and what the seed adds. The seed can use all that is in
/// `conversation_viewer_base.js`.
pub fn seeded(seed: &str) -> OneAgent {
    let base = include_str!("../seeds/conversation_viewer_base.js");
    OneAgent {
        task: json!({ "agent": null }),
        without_session: true,
        after: format!("{base}\n{seed}"),
        ..OneAgent::default()
    }
}

/// Asks for the conversation of a session, as the buttons of the app do. `tab` is the column to show, or null.
#[track_caller]
pub fn ask_for(page: &Page, session: &str, tab: &Value) {
    page.evaluate_with(
        "([session, tab]) => {
          window.__zustandStores.session.getState().setConversationSessionId(session, tab);
        }",
        json!([session, tab]),
    );
}

/// The same with a turn to go to, as a result of the search does it.
#[track_caller]
pub fn ask_for_turn(page: &Page, session: &str, turn: &str) {
    page.evaluate_with(
        "([session, turn]) => {
          const state = window.__zustandStores.session.getState();
          state.setScrollToTurnUuid(turn);
          state.setConversationSessionId(session);
        }",
        [session, turn],
    );
}

/// Asks for a turn alone. The window that is open goes there, or the next one that opens.
#[track_caller]
pub fn scroll_to_turn(page: &Page, turn: &str) {
    page.evaluate_with(
        "(turn) => { window.__zustandStores.session.getState().setScrollToTurnUuid(turn); }",
        turn,
    );
}

pub fn row(page: &Page, turn: &str) -> Locator {
    page.locator(&format!("[data-turn-uuid=\"{turn}\"]"))
}

/// What lights up in a turn that was asked for. It fades after a moment.
pub fn highlight(page: &Page, turn: &str) -> Locator {
    row(page, turn).locator(r#"[data-highlighted="true"]"#)
}

#[track_caller]
pub fn expect_some(found: &Locator) {
    poll(|| found.count()).until(|count| *count > 0);
}

#[track_caller]
pub fn clipboard(page: &Page) -> String {
    page.read("() => navigator.clipboard.readText()", ())
}
