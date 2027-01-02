//! When the first board can be used, as the page knows it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use kangentic_ui_board::board_page::BoardPage;
use kangentic_ui_board::first_cards::{CardFill, ShownColumns, draw_the_screen_first};
use kangentic_ui_common::page::{Listener, Timeout, next_frame, window};
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::board::{BoardField, BoardState, BoardView};
use kangentic_ui_stores_board::screen::Screens;

use crate::page::first_link::{FirstBoardGate, open_late};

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

/// For the log, when the one message has no first board in it.
pub fn say_why_there_is_none(why: String) {
    tracing::warn!(why, "the first board did not come in one message");
}

/// How many tasks each column of the open board has that has any.
fn column_counts(board: &BoardState) -> Vec<usize> {
    let mut counts = HashMap::new();
    let tasks = board.open_tasks();
    for task in tasks.iter() {
        *counts.entry(task.swimlane_id.as_str()).or_insert(0) += 1;
    }
    counts.into_values().collect()
}

/// Opens the gate once the first board is on the screen, or no project is open, or a person does something, or it takes
/// too long. A board that could not be read counts as one. It lasts as long as what comes back is kept.
///
/// That first board has the cards that fit on the screen, and the others follow. So has each board that
/// opens later, of this project or another, and one that comes back from the Backlog. Call it in the page's root.
pub fn open_when_used(page: &BoardPage, gate: FirstBoardGate) -> [Subscription; 2] {
    draw_the_screen_first();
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
    let say = |held| {
        tracing::warn!(
            held,
            "the first board took too long, and these messages waited for it"
        );
    };
    let patience = open_late(open.clone(), say, Timeout::new);
    ends.replace(Ends {
        _person: person,
        _patience: patience,
    });

    let nothing_to_draw = Cell::new(Some(open.clone()));
    let no_project = page.projects.store().subscribe(move |state, _| {
        if !state.hydrated || state.current_project.is_some() {
            return;
        }
        let Some(open) = nothing_to_draw.take() else {
            return;
        };
        next_frame(move || next_frame(move || drop(open())));
    });
    let (fill, board) = (CardFill::new(Screens::here()), page.board.clone());
    let shown = ShownColumns::default();
    let opens = Cell::new(Some(open));
    let board = page.board.store().subscribe(move |state, changed| {
        if !state.hydrated {
            return;
        }
        let may_be_another = [BoardField::Swimlanes, BoardField::OpenBoardId];
        let is_another = may_be_another.iter().any(|field| changed.contains(field)) && {
            let lanes = state.open_lanes();
            let columns = lanes.iter().map(|column| column.id.clone());
            shown.change_to(columns.collect())
        };
        let comes_back =
            changed.contains(&BoardField::ActiveView) && state.active_view == BoardView::Board;
        let open = opens.take();
        if open.is_some() {
            mark("board-read");
        } else if !is_another && !comes_back {
            return;
        }
        let turn = fill.begin(state.open_tasks().iter().count());
        let is_start = open.is_some();
        let (rest, board) = (fill.clone(), board.clone());
        let drawn = move || {
            if let Some(open) = open {
                mark("board");
                drop(open());
            }
            rest.draw_the_rest(turn, move || column_counts(&board.get()));
        };
        if is_start {
            // The first frame draws what changed, and the second comes once it is on the screen.
            next_frame(move || next_frame(drawn));
        } else {
            fill.after_the_picture(drawn);
        }
    });
    [no_project, board]
}
