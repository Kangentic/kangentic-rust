//! The Conversation tab, and the ways into it from the route.
use serde_json::json;

use super::report::full_report;
use super::{App, Completed, PROJECT, TASK, reported, session_of_the_window};
use crate::board::toast_count_right_now;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::values::assert_matches;

/// The full report, with a conversation to it.
fn with_conversation() -> Completed {
    Completed {
        conversation: true,
        ..reported(full_report())
    }
}

/// The tab of a column above the conversation.
fn column_tab(around: &impl Find, lane: &str) -> Locator {
    around.get_by_test_id(&format!("conversation-route-tabs-{lane}"))
}

impl App {
    fn conversation(&self) -> Locator {
        self.get_by_test_id("completed-panel-conversation")
    }

    fn conversation_window(&self) -> Locator {
        self.get_by_test_id("conversation-window")
    }
}

pub fn reads_the_newest_session() {
    let app = with_conversation().launch();
    app.record(&["transcripts.listSessions", "transcripts.get"]);
    app.open_task();
    // The window itself asks once whether there is any conversation. Only what the tab asks counts.
    app.forget_asked();
    app.tab("Conversation").click();
    expect(&app.conversation().get_by_text("REVIEW_TURN")).to_be_visible();
    expect(&app.conversation_window()).to_have_count(0);

    let lists = app.asked("transcripts.listSessions");
    assert!(!lists.is_empty());
    for values in lists {
        assert_eq!(values, json!([TASK, PROJECT]));
    }
    let reads = app.asked("transcripts.get");
    assert!(!reads.is_empty());
    for values in reads {
        let wanted = json!({ "sessionId": "sess-newest", "projectId": PROJECT });
        assert_matches(&values[0], &wanted);
    }
}

pub fn no_history() {
    let app = Completed::default().open();
    app.tab("Conversation").click();
    expect(&app.get_by_test_id("completed-conversation-empty"))
        .to_have_text("This task has no conversation history");
    assert_eq!(toast_count_right_now(&app.page, ""), 0);
    expect(&app.conversation_window()).to_have_count(0);
}

pub fn from_a_pill() {
    let app = with_conversation().open();
    app.pill_of("Code Review").click();
    app.expect_tab("Conversation");
    let panel = app.conversation();
    expect(&column_tab(&panel, "lane-review")).to_have_attribute("aria-selected", "true");
    expect(&panel.get_by_text("REVIEW_TURN")).to_be_visible();
    expect(&panel.get_by_text("EXECUTING_FIRST")).to_have_count(0);

    app.tab("Summary").click();
    app.pill_of("Executing").click();
    expect(&column_tab(&panel, "lane-executing")).to_have_attribute("aria-selected", "true");
    expect(&app.conversation_window()).to_have_count(0);
}

pub fn from_a_stay() {
    let app = with_conversation().open();
    // The second stay in Executing, from 04:30.
    app.get_by_test_id("route-visit").nth(1).click();
    expect(&column_tab(&app, "lane-executing")).to_have_attribute("aria-selected", "true");
    let turn = app.locator(r#"[data-turn-uuid="turn-executing-second"] [data-highlighted="true"]"#);
    poll(|| turn.count()).to_be(1);
}

pub fn beside_a_window() {
    let app = with_conversation().open();
    // As a hit of the search leaves it: a window with the older session.
    app.page.evaluate(
        "() => { window.__zustandStores.session.getState().setConversationSessionId('sess-older'); }",
    );
    let window = app.conversation_window();
    expect(&window).to_be_visible();
    // The window can lie over the pill, so the click does not come from the mouse.
    app.pill_of("Code Review")
        .dispatch_event("click", &json!({}));
    let in_the_tab = column_tab(&app.conversation(), "lane-review");
    expect(&in_the_tab).to_have_attribute("aria-selected", "true");

    // Now there are two conversations, and the window still has its own column and its own session.
    expect(&window).to_have_count(1);
    expect(&column_tab(&window, "lane-review"))
        .not()
        .to_have_attribute("aria-selected", "true");
    assert_eq!(session_of_the_window(&app.page), json!("sess-older"));
}
