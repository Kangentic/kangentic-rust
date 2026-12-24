//! What the main process tells about the settings of the open board.

use kangentic_artifact_viewer::bridge::messages::board_config;
use kangentic_ui_hooks::session_update_coalescer::ReloadKey;
use kangentic_ui_stores_board::Subscription;

use crate::main_window::MainWindow;

/// Loads the board again, but not while a card is dragged.
pub(super) fn reload_board(app: &MainWindow) {
    let board = app.stores.board.clone();
    let reload = move || drop(board.load_board());
    app.updates.enqueue_reload(ReloadKey::Board, reload);
}

fn receive_change(app: &MainWindow, push: board_config::OnChanged) {
    let board = &app.stores.board;
    board.set(|state| state.pending_config_change = Some(push.project_id.clone()));
    if app.stores.configs.get().config.skip_board_config_confirm {
        let board = board.clone();
        let apply = move || drop(board.apply_config_change());
        app.updates.enqueue_reload(ReloadKey::ApplyConfig, apply);
    }
}

pub(super) fn follow(app: &MainWindow) -> Vec<Subscription> {
    vec![
        app.hear(receive_change),
        app.hear(|app, push: board_config::OnWarnings| {
            let board = &app.stores.board;
            board.receive_open_config_warnings(&push.project_id, push.warnings);
        }),
        app.hear(|app, push: board_config::OnLocalApplied| {
            if app.project_id() == Some(push.project_id) {
                reload_board(app);
                drop(app.stores.board.load_shortcuts());
            }
        }),
        app.hear(|app, push: board_config::OnBoardProfilesChanged| {
            if app.project_id() == Some(push.project_id) {
                drop(app.stores.board.load_board_profiles());
            }
        }),
    ]
}
