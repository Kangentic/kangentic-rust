//! A task that was dragged to Done is among the finished ones, and no longer among those on the board.
//!
//! While it is on its way the core still has it on the board. A board that loads in that time must not draw it in Done as an open card.
use serde_json::Value;

use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::one_agent::TASK;
use crate::page::Page;
use crate::runner::File;

use super::move_to_done_confirm::dragging::{
    NONE_IN_FLIGHT, TITLE, board_says, card, card_in, lane, one_card, press_card,
};

pub const FILE: File = File::free(&[
    (
        "Move to Done - archive state consistency > dragged task ends up in archivedTasks and not in tasks",
        archived,
    ),
    (
        "Move to Done - archive state consistency > a racing loadBoard during completion does not re-paint the card in the dropzone",
        racing_load,
    ),
]);

/// Opens the board and drags its card into Done.
#[track_caller]
fn launch_and_drop() -> Page {
    let page = one_card(Value::Null).launch();
    expect(&card_in(&page, "Executing", TITLE)).to_be_visible();

    let overlay = page.locator(".drag-overlay");
    let (x, y) = press_card(&page, &card(&page, TITLE), "Done", 120.0);
    overlay.wait_attached(3_000);
    page.mouse_move_in(x, y, 15);
    lane(&page, "Done")
        .locator(".drop-zone-active")
        .wait_visible(3_000);
    page.mouse_up();
    overlay.wait_detached(3_000);
    page
}

#[track_caller]
fn expect_landed(page: &Page) {
    poll(|| board_says(page, NONE_IN_FLIGHT))
        .timeout(3_000)
        .to_be(true);
}

/// Whether the board has the task in this list of its own.
#[track_caller]
fn is_among(page: &Page, list: &str) -> bool {
    let expression = format!("state.{list}.some((task) => task.id === '{TASK}')");
    board_says(page, &expression) == true
}

/// The card as an open one, where Done takes a drop.
fn open_card(page: &Page) -> Locator {
    page.locator("[data-done-drop-zone]")
        .locator(&format!("text={TITLE}"))
}

fn archived() {
    let page = launch_and_drop();
    expect_landed(&page);
    assert!(!is_among(&page, "tasks"));
    assert!(is_among(&page, "archivedTasks"));
    expect(&open_card(&page)).to_have_count(0);
}

fn racing_load() {
    let page = launch_and_drop();
    // The task is on its way for about half a second, so this looks often.
    poll(|| board_says(&page, "state.completingTaskIds.size > 0"))
        .timeout(3_000)
        .pauses(&[30])
        .to_be(true);
    page.evaluate("() => { void window.__zustandStores.board.getState().loadBoard(); }");
    expect(&open_card(&page)).to_have_count(0);
    expect_landed(&page);
    expect(&open_card(&page)).to_have_count(0);
    assert!(is_among(&page, "archivedTasks"));
}
