//! Brings a page that panicked back to where it was. The window loads it again (`page_recovery.rs`).
//!
//! The core knows the open project and has every window over the board, and a window beside the main one is told what it shows.
//! Only whether the board or the backlog is in view lives in the page alone. It is written down whenever it changes, because a
//! page that has panicked can read nothing of its own any more.
//!
//! It is kept for the page and not for the app, so a start shows the board.

use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::board::{Board, BoardField, BoardView};
use web_sys::Storage;

const VIEW: &str = "kangentic-view";
const HAS_PANICKED: &str = "kangentic-has-panicked";
const BACKLOG: &str = "backlog";

fn storage() -> Option<Storage> {
    web_sys::window()?.session_storage().ok()?
}

/// The next load goes back to where this one is. A panic calls it, so it reads nothing of the page.
pub fn page_has_panicked() {
    if let Some(storage) = storage() {
        // Without it the page starts on the board.
        let _ = storage.set_item(HAS_PANICKED, "1");
    }
}

fn was_in_backlog(storage: &Storage) -> bool {
    let is = |name, expected: &str| {
        let kept = storage.get_item(name).ok().flatten();
        kept.as_deref() == Some(expected)
    };
    let was = is(HAS_PANICKED, "1") && is(VIEW, BACKLOG);
    // One that stays only makes a later load open the backlog again.
    let _ = storage.remove_item(HAS_PANICKED);
    was
}

/// Goes back there, and remembers each change from then on.
pub fn keep_place(board: &Board) -> Option<Subscription> {
    let storage = storage()?;
    if was_in_backlog(&storage) {
        board.set_active_view(BoardView::Backlog);
    }
    let remember = move |view| {
        let view = match view {
            BoardView::Board => "board",
            BoardView::Backlog => BACKLOG,
        };
        // Without it a page that panicked comes back to the view from before.
        let _ = storage.set_item(VIEW, view);
    };
    remember(board.get().active_view);
    Some(board.store().subscribe(move |state, changed| {
        if changed.contains(&BoardField::ActiveView) {
            remember(state.active_view);
        }
    }))
}
