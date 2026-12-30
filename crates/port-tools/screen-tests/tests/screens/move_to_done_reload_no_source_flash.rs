//! A card on its way to Done does not show up in its old column when the board loads in that time.
//!
//! The task moves only at the end of the flight, so until then the core still has it in the old column, and so has each answer.
use serde_json::Value;

use crate::expect::{expect, poll};
use crate::one_agent::{OneAgent, TASK};
use crate::page::Page;
use crate::runner::File;

use super::move_to_done_confirm::dragging::{
    SECOND, SECOND_TITLE, TITLE, board_says, card_in, drop_on_done, expect_archived, flying,
    has_seen_card, one_card, second_card, watch_column,
};

pub const FILE: File = File::free(&[
    (
        "Move to Done - no source-column flash when a reload races the fly > reload mid-flight never re-shows the card in \"Executing\"",
        from_executing,
    ),
    (
        "Move to Done - no source-column flash when a reload races the fly > reload mid-flight never re-shows the card in \"Merge\"",
        from_merge,
    ),
]);

#[track_caller]
fn load_board(page: &Page) {
    page.evaluate("() => window.__zustandStores.board.getState().loadBoard()");
}

/// Drops the card of this column on Done, on a board with a card in Executing and one in Merge.
#[track_caller]
fn load_during_flight(column: &str, task: &str, title: &str) {
    let page = OneAgent {
        after: second_card("lane-5", 0),
        ..one_card(Value::Null)
    }
    .launch();
    let source = card_in(&page, column, title);
    expect(&source).to_be_visible();
    drop_on_done(&page, title);

    // The flight takes half a second, so this looks often.
    poll(|| page.evaluate("() => document.querySelector('.flying-card') !== null"))
        .timeout(3_000)
        .pauses(&[30])
        .to_be(true);
    watch_column(&page, column, title);
    load_board(&page);
    expect_archived(&page, task, 5_000);
    assert!(!has_seen_card(&page), "the card was in its old column");
    expect(&source).to_have_count(0);
    expect(&flying(&page)).to_have_count(0);

    // One more answer after the end must not bring it back either.
    load_board(&page);
    let is_only_finished = format!(
        "!state.tasks.some((task) => task.id === '{task}') && state.archivedTasks.some((task) => task.id === '{task}')"
    );
    poll(|| board_says(&page, &is_only_finished))
        .timeout(3_000)
        .to_be(true);
}

fn from_executing() {
    load_during_flight("Executing", TASK, TITLE);
}

fn from_merge() {
    load_during_flight("Merge", SECOND, SECOND_TITLE);
}
