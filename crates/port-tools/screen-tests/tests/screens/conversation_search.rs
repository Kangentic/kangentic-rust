//! The search in the window of a conversation: its key, the list of results and the way through them, a result inside a folded tool, and
//! what Escape does.
use serde_json::Value;

use super::conversation_viewer::conversations::{ask_for, expect_some, seeded};
use crate::expect::expect;
use crate::locator::{Click, Find, Locator};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Conversation Viewer - in-viewer search > Mod+F focuses the search input while the conversation window is focused, without also triggering board find",
        key,
    ),
    (
        "Conversation Viewer - in-viewer search > typing a query lists matching turns with a count, and clicking a result navigates and flashes it",
        results,
    ),
    (
        "Conversation Viewer - in-viewer search > prev/next navigation cycles through matches and wraps, updating the count",
        next_and_previous,
    ),
    (
        "Conversation Viewer - in-viewer search > a hit inside a folded tool result auto-expands the owning tool card on navigate",
        folded_result,
    ),
    (
        "Conversation Viewer - in-viewer search > Escape blurs the search input without closing the window; a second Escape then closes it",
        escape,
    ),
    (
        "Conversation Viewer - in-viewer search > a query with no matches shows \"No results\" and disables prev/next",
        no_results,
    ),
]);

struct Search {
    page: Page,
    window: Locator,
    input: Locator,
    /// Such as "1 of 2".
    count: Locator,
    list: Locator,
    results: Locator,
}

impl Search {
    #[track_caller]
    fn open() -> Self {
        let page = seeded(include_str!("seeds/conversation_search.js")).launch();
        ask_for(&page, "session-search", &Value::Null);
        let window = page.get_by_test_id("conversation-window");
        expect(&window).to_be_visible();
        expect(&page.get_by_test_id("conversation-view")).to_be_visible();
        Self {
            window,
            input: page.get_by_test_id("conversation-search-input"),
            count: page.get_by_test_id("conversation-search-count"),
            list: page.get_by_test_id("conversation-search-results"),
            results: page.get_by_test_id("conversation-search-result"),
            page,
        }
    }

    /// The keys go to the window that was clicked last. Else they are the board's.
    #[track_caller]
    fn focus_window(&self) {
        self.page
            .get_by_test_id("conversation-titlebar")
            .click_with(Click {
                position: Some((200.0, 10.0)),
                ..Click::default()
            });
    }

    #[track_caller]
    fn expect_next(&self, count: &str) {
        self.page.get_by_test_id("conversation-search-next").click();
        expect(&self.count).to_have_text(count);
    }
}

fn key() {
    let search = Search::open();
    search.focus_window();
    search.page.press("ControlOrMeta+F");
    expect(&search.input).to_be_focused();
    // The board has a search on the same key.
    expect(&search.page.get_by_test_id("search-palette-input")).to_have_count(0);
}

fn results() {
    let search = Search::open();
    search.input.fill("retry backoff");
    expect(&search.list).to_be_visible();
    expect(&search.results).to_have_count(2);

    search.results.first().click();
    expect_some(&search.page.locator(r#"[data-highlighted="true"]"#));
    expect(&search.count).to_have_text("1 of 2");
}

fn next_and_previous() {
    let search = Search::open();
    search.input.fill("retry backoff");
    expect(&search.list).to_be_visible();
    search.expect_next("1 of 2");
    search.expect_next("2 of 2");
    search.expect_next("1 of 2");

    search.input.press("Shift+Enter");
    expect(&search.count).to_have_text("2 of 2");
}

fn folded_result() {
    let search = Search::open();
    search.input.fill("FOLDED_RESULT_MARKER");
    let result = search.results.first();
    expect(&result).to_be_visible();
    result.click();
    expect(&search.page.get_by_text("FOLDED_RESULT_MARKER")).to_be_visible();
}

fn escape() {
    let search = Search::open();
    search.focus_window();
    search.input.click();
    expect(&search.input).to_be_focused();

    search.input.press("Escape");
    expect(&search.input).not().to_be_focused();
    expect(&search.page.get_by_test_id("conversation-search-bar")).to_be_visible();
    expect(&search.window).to_be_visible();

    search.page.press("Escape");
    expect(&search.window).to_have_count(0);
}

fn no_results() {
    let search = Search::open();
    search.input.fill("nothing matches this string anywhere");
    expect(&search.count).to_have_text("No results");
    expect(&search.page.get_by_test_id("conversation-search-next")).to_be_disabled();
    expect(&search.page.get_by_test_id("conversation-search-previous")).to_be_disabled();
    expect(&search.list).to_have_count(0);
}
