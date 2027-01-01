//! The shortcut that switches between the board and the backlog.

use kangentic_ui_hooks::input::use_keybinding::{KeybindingOptions, use_keybinding};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores_board::board::BoardView;

use crate::frame::use_frame;

pub fn use_view_toggle() {
    let frame = use_frame();
    let has_project = use_store(&frame.projects, |state| state.current_project.is_some());
    use_keybinding(
        "view.toggleBoardBacklog",
        move |_| {
            frame
                .host
                .set_active_view(match frame.board.get().active_view {
                    BoardView::Board => BoardView::Backlog,
                    BoardView::Backlog => BoardView::Board,
                });
        },
        KeybindingOptions {
            enabled: has_project,
            stop_propagation: false,
            ..KeybindingOptions::default()
        },
    );
}
