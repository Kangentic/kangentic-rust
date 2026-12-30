//! The scrollbar of a conversation. It is there only when the turns are higher than the window, and only then the rows leave room for it.
use serde_json::Value;

use super::conversation_viewer::conversations::{ask_for, seeded};
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Conversation Viewer - scrollbar rail and row padding reclaim > content that fits the viewport hides the rail and rows use the plain left-matching right padding",
        fits,
    ),
    (
        "Conversation Viewer - scrollbar rail and row padding reclaim > content taller than the viewport shows the rail and rows widen their right padding to clear it",
        is_taller,
    ),
]);

/// As much as on the left.
const USUAL_PADDING: &str = "12px";
/// The scrollbar and its margin take 11 of these.
const PADDING_BESIDE_SCROLLBAR: &str = "23px";

#[track_caller]
fn open(session: &str) -> Page {
    let page = seeded(
        "{
          const { user, assistant } = window.__turns;
          window.__seedConversations(
            window.__conversation('session-short', [user('turn-short', Date.now(), 'SHORT_CONTENT_MARKER')]),
            window.__conversation('session-long', Array.from({ length: 60 }, (_, index) => (
              (index % 2 === 0 ? user : assistant)(`turn-${index}`, Date.now() + index, `LONG_CONTENT_MARKER number ${index}`)
            ))),
          );
        }",
    )
    .launch();
    ask_for(&page, session, &Value::Null);
    expect(&page.get_by_test_id("conversation-view")).to_be_visible();
    page
}

/// The app writes this number on the row itself, so it is the same with every font.
#[track_caller]
fn expect_padding(page: &Page, padding: &str) {
    let row = page.get_by_test_id("conversation-row-gap").first();
    poll(|| row.evaluate("(row) => row.style.paddingRight")).to_be(padding);
}

fn fits() {
    let page = open("session-short");
    expect(&page.get_by_text("SHORT_CONTENT_MARKER")).to_be_visible();
    expect(&page.get_by_test_id("conversation-scrollbar-rail")).to_have_count(0);
    expect_padding(&page, USUAL_PADDING);
}

fn is_taller() {
    let page = open("session-long");
    expect(&page.get_by_text("LONG_CONTENT_MARKER").first()).to_be_visible();
    expect(&page.get_by_test_id("conversation-scrollbar-rail")).to_be_visible();
    expect_padding(&page, PADDING_BESIDE_SCROLLBAR);
}
