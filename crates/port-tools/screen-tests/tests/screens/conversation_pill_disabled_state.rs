//! The button "View conversation" in the window of a task. It can be pressed only when there is something to show: a session that runs, or
//! one that the list of conversations has.
use super::conversation_viewer::conversations::seeded;
use crate::board::open_also;
use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, TASK};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Conversation pill disabled state > a task with no session (live or historical) shows the pill and kebab item disabled",
        no_session,
    ),
    (
        "Conversation pill disabled state > a paused row with no session record behind it does not enable the pill",
        paused_with_no_record,
    ),
    (
        "Conversation pill disabled state > a running session enables the pill without any entry in the transcript listing",
        running,
    ),
    (
        "Conversation pill disabled state > a suspended row that has a session record enables the pill once the listing resolves",
        paused_with_a_record,
    ),
    (
        "Conversation pill disabled state > a task with historical session history enables the pill once the check resolves",
        old_session,
    ),
]);

/// Opens the window of a task, and has its button. A click on the card would open a task without a session to be edited.
#[track_caller]
fn pill_of(task: &str) -> Locator {
    let page = OneAgent {
        lane: Some("Code Review"),
        ..seeded(include_str!("seeds/conversation_pill_disabled_state.js"))
    }
    .launch();
    open_also(&page, task);
    page.get_by_test_id("task-detail-dialog")
        .wait_visible(5_000);
    let pill = page.get_by_test_id("conversation-pill");
    expect(&pill).to_be_visible();
    pill
}

fn no_session() {
    let pill = pill_of(TASK);
    expect(&pill).to_be_disabled();
    expect(&pill).to_have_accessible_name("View conversation");
    expect(&pill).to_have_accessible_description("No conversation history for this task yet");

    let page = pill.page();
    page.get_by_test_id("task-detail-dialog")
        .locator(r#"[aria-label="Actions"]"#)
        .click();
    let item = page.get_by_test_id("view-conversation-btn");
    expect(&item).to_be_visible();
    expect(&item).to_be_disabled();
}

/// When the app starts, a task that was paused gets a session that stands for the old one. Here there was none.
fn paused_with_no_record() {
    expect(&pill_of("task-placeholder")).to_be_disabled();
}

fn running() {
    expect(&pill_of("task-running")).to_be_enabled();
}

fn paused_with_a_record() {
    expect(&pill_of("task-paused")).to_be_enabled();
}

fn old_session() {
    let pill = pill_of("task-history");
    expect(&pill).to_be_enabled();
    expect(&pill).to_have_accessible_name("View conversation");
    expect(&pill).to_have_accessible_description("");
}
