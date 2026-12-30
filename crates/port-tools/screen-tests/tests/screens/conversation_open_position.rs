//! Where a conversation opens: at its last turn, or at the one that was asked for.
use serde_json::Value;

use super::conversation_viewer::conversations::{
    ask_for, ask_for_turn, expect_some, highlight, seeded,
};
use crate::expect::expect;
use crate::locator::Find;
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Conversation Viewer - open-at-position > opening with no scrollToTurnUuid shows the LATEST message immediately, not the top of the transcript",
        opens_at_the_end,
    ),
    (
        "Conversation Viewer - open-at-position > an explicit scrollToTurnUuid still wins over the default bottom-open position",
        opens_at_a_turn,
    ),
]);

/// Sixty turns, which the window has no room for.
#[track_caller]
fn launch() -> Page {
    seeded(
        "window.__seedConversations(window.__conversation('session-long', Array.from({ length: 60 }, (_, index) => {
          const { user, assistant } = window.__turns;
          const words = { 0: 'FIRST_ENTRY_MARKER', 59: 'LAST_ENTRY_MARKER' }[index] ?? `filler turn number ${index}`;
          return (index % 2 === 0 ? user : assistant)(`turn-${index}`, Date.now() + index, words);
        })));",
    )
    .launch()
}

fn opens_at_the_end() {
    let page = launch();
    ask_for(&page, "session-long", &Value::Null);
    expect(&page.get_by_test_id("conversation-view")).to_be_visible();
    expect(&page.get_by_text("LAST_ENTRY_MARKER")).to_be_visible();
    // A row that is not in view is not in the page.
    expect(&page.get_by_text("FIRST_ENTRY_MARKER")).to_have_count(0);
}

fn opens_at_a_turn() {
    let page = launch();
    ask_for_turn(&page, "session-long", "turn-0");
    expect(&page.get_by_test_id("conversation-view")).to_be_visible();
    expect(&page.get_by_text("FIRST_ENTRY_MARKER")).to_be_visible();
    expect_some(&highlight(&page, "turn-0"));
}
