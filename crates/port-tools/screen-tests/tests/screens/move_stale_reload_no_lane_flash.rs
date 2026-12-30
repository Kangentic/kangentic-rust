//! A card that was moved stays in its new column, also when an older answer of the core comes in.
//!
//! The board can ask for its tasks just before a move and get the answer after it. That answer still has the card in its old column.
//! It once put the card back there for a moment. So the board holds the card in the new column until an answer has the move in it.
use crate::expect::{expect, poll};
use crate::runner::File;

use super::move_to_done_confirm::dragging::{
    TITLE, board_says, card_in, column_of_card, expect_drag_began, has_seen_card, one_card,
    press_card, watch_column,
};

pub const FILE: File = File::free(&[(
    "Move to another column - no source-lane flash when a pre-write reload lands > a tasks.list() issued before the write cannot pull the card back to its source lane",
    old_answer,
)]);

fn old_answer() {
    let page = one_card(serde_json::Value::Null).launch();
    let source = card_in(&page, "Executing", TITLE);
    let target = card_in(&page, "To Do", TITLE);
    expect(&source).to_be_visible();

    // The answer from before the move is held back, and so is the end of the move.
    page.evaluate(
        "() => {
          window.__mockHoldNextTaskList = true;
          window.__mockTaskMoveDeferred = true;
          void window.__zustandStores.board.getState().loadBoard();
        }",
    );
    let (x, y) = press_card(&page, &source.first(), "To Do", 140.0);
    expect_drag_began(&page, 3_000);
    page.mouse_move_in(x, y, 15);
    page.mouse_up();
    expect(&target).timeout(3_000).to_be_visible();

    // From here on each frame counts, because the end of the move would soon mend what the old answer did.
    watch_column(&page, "Executing", TITLE);
    page.evaluate("() => { window.__mockReleaseTaskList?.(); }");
    // The board takes the old answer, and draws the card in its new column all the same.
    poll(|| column_of_card(&page))
        .timeout(3_000)
        .to_be("Executing");
    expect(&target).to_be_visible();

    page.evaluate("() => { window.__mockTaskMoveResolve?.(); }");
    poll(|| column_of_card(&page)).timeout(5_000).to_be("To Do");
    assert!(!has_seen_card(&page), "the card was in its old column");
    expect(&source).to_have_count(0);
    expect(&target).to_be_visible();
    // A hold that stayed would keep the card there for ever.
    poll(|| board_says(&page, "state.lanePins.size === 0"))
        .timeout(3_000)
        .to_be(true);
}
