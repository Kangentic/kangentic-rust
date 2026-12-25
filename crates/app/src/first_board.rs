//! When the first board can be used, as the page knows it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use kangentic_ui_common::page::{Listener, Timeout, next_frame, window};
use kangentic_ui_stores_board::{Board, Subscription};

use crate::first_link::FirstBoardGate;

/// A page that shows no board still gets everything else after this. A window that is covered draws nothing.
const PATIENCE_MS: i32 = 3000;

/// Notes a step in the browser's own list of times, which a script can read afterwards.
pub fn mark(step: &str) {
    if let Some(performance) = window().and_then(|window| window.performance()) {
        // Fails only for the names the browser keeps for itself.
        let _ = performance.mark(step);
    }
}

/// What ends the wait. All of it goes away with the first that happens.
#[derive(Default)]
struct Ends {
    _person: Vec<Listener>,
    _patience: Option<Timeout>,
}

/// Opens the gate once the first board is on the screen, or a person does something, or it takes too long. A board that
/// could not be read counts as one. It lasts as long as what comes back is kept.
pub fn open_when_used(board: &Board, gate: FirstBoardGate) -> Subscription {
    let ends = Rc::new(RefCell::new(Ends::default()));
    let open = {
        let ends = Rc::clone(&ends);
        move || {
            // One of them may be what runs now, so they go after it.
            let ends = ends.take();
            next_frame(move || drop(ends));
            gate.open()
        }
    };
    let person = window().map_or_else(Vec::new, |window| {
        let hear = |name| {
            let open = open.clone();
            Listener::capture(&window, name, move |_| drop(open()))
        };
        vec![hear("pointerdown"), hear("keydown")]
    });
    let waited = open.clone();
    let patience = Timeout::new(PATIENCE_MS, move || {
        let held = waited();
        if !held.is_empty() {
            let held = held.join(", ");
            tracing::warn!(
                held,
                "the first board took too long, and these messages waited for it"
            );
        }
    });
    ends.replace(Ends {
        _person: person,
        _patience: patience,
    });

    let drawn = Cell::new(Some(move || {
        mark("board");
        drop(open());
    }));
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
