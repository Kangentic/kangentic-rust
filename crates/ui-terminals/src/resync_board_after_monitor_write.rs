//! Brings the board up to date after a change that did not go through it, such as one the monitor made. The main
//! process says nothing about what this window changed itself.

use kangentic_ui_board::board_page::BoardPage;
use kangentic_ui_hooks::session_update_coalescer::ReloadKey;

/// Loads the open project's board and backlog again, or has another project load when it is opened next. The monitor's
/// own window has no board: there the main process tells the main window.
pub fn resync_board_after_monitor_write(page: &BoardPage, project_id: &str) {
    if page.others.is_pop_out_window() {
        return;
    }
    if page.project_id().as_deref() != Some(project_id) {
        page.configs.project_cache().invalidate(project_id);
        return;
    }
    let (board, backlog) = (page.board.clone(), page.backlog.clone());
    page.session_updates
        .enqueue_reload(ReloadKey::Board, move || drop(board.load_board()));
    page.session_updates
        .enqueue_reload(ReloadKey::Backlog, move || drop(backlog.load_backlog()));
}
