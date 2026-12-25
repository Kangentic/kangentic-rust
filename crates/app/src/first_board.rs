//! When the first board can be used, as the page knows it.

use std::cell::Cell;
use std::rc::Rc;

use kangentic_ui_common::page::{next_frame, window};
use kangentic_ui_stores_board::{Board, Subscription};

/// Notes a step in the browser's own list of times, which a script can read afterwards.
pub fn mark(step: &str) {
    if let Some(performance) = window().and_then(|window| window.performance()) {
        // Fails only for the names the browser keeps for itself.
        let _ = performance.mark(step);
    }
}

/// Calls `drawn` once, when the first board is on the screen. A board that could not be read counts too.
pub fn when_drawn(board: &Board, drawn: impl FnOnce() + 'static) -> Subscription {
    let drawn = Rc::new(Cell::new(Some(drawn)));
    board.store().subscribe(move |state, _| {
        if !state.hydrated {
            return;
        }
        let Some(drawn) = drawn.take() else { return };
        mark("board-read");
        // The first frame draws what changed, and the second comes once it is on the screen.
        next_frame(move || next_frame(drawn));
    })
}
