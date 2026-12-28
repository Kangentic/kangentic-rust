//! Closes a task's window once the task leaves the board: finished, deleted or sent to the backlog.

use kangentic_ui_hooks::reactive::{use_effect_with, use_store};
use kangentic_ui_stores_board::BoardState;

use super::window_parking::is_in_done_lane;
use crate::app::WindowsApp;
use crate::store::types::{WindowContentKind, WindowMap};

/// The windows whose task is off the board, or about to be: a card dropped on Done counts before it is saved.
#[must_use]
pub fn windows_to_close(windows: &WindowMap, board: &BoardState) -> Vec<String> {
    let has_left = |task_id: &str| {
        let task = board.tasks.iter().find(|task| task.id == task_id);
        board.completing_task_ids.contains(task_id)
            || task.is_none_or(|task| is_in_done_lane(board, task))
    };
    windows
        .values()
        .filter(|window| window.kind == WindowContentKind::TaskDetail)
        // It was opened to look at a finished task.
        .filter(|window| !window.opened_done)
        // Its task is on the board of another project.
        .filter(|window| window.retained_project_id.is_none())
        .filter(|window| has_left(&window.anchor))
        .map(|window| window.id.clone())
        .collect()
}

pub fn use_window_auto_close_on_done(app: &WindowsApp) {
    let windows = use_store(app.layers.board.store(), |state| state.windows.clone());
    let board = use_store(&app.board, |board| {
        (
            board.tasks.clone(),
            board.swimlanes.clone(),
            board.completing_task_ids.clone(),
        )
    });
    let app = app.clone();
    use_effect_with((windows, board), move |(windows, _)| {
        for id in windows_to_close(windows, &app.board.get()) {
            app.layers.board.close_window(&id);
        }
        None
    });
}
