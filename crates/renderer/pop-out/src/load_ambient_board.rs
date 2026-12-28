use super::app::PopOutApp;
use kangentic_ui_stores_board::screen::Life;

/// Finds out which project is open, and then loads its board.
pub(super) fn load_ambient_board(app: &PopOutApp, life: &Life) {
    let (app, life, project) = (app.clone(), life.clone(), app.stores.load_current_project());
    let window = app.clone();
    drop(window.start(async move {
        project.await;
        if !life.is_over() {
            drop(app.board.load_board());
        }
    }));
}
