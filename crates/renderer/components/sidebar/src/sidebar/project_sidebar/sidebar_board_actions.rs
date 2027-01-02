//! What the left panel does with a project's boards (`sidebar-board-actions.ts` of 0.77.0): it asks the core, says in a
//! toast what the screen does not show, and opens the board that was asked for.

use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_domain::project_boards::{
    board_delete_block_message, board_name_taken_message, board_with_name,
    tasks_already_deleted_message,
};
use kangentic_shared_types::{ProjectBoardCreateInput, ProjectBoardDeleteResult};
use kangentic_ui_hooks::ipc_error::ipc_failure_toast_fields;
use kangentic_ui_hooks::projects::sidebar_app::SidebarApp;
use kangentic_ui_stores::projects::OpenProjectOutcome;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;

fn is_open(app: &SidebarApp, project_id: &str) -> bool {
    app.projects.get().current_id() == Some(project_id)
}

/// Opens a project unless it is the open one. False when it did not open, which the store has told, or when another
/// project was opened meanwhile.
async fn ensure_project_open(app: &SidebarApp, project_id: &str) -> bool {
    if is_open(app, project_id) {
        return true;
    }
    let outcome = app.projects.open_project(project_id).await;
    outcome == OpenProjectOutcome::Opened && is_open(app, project_id)
}

fn toast_failure(app: &SidebarApp, title: String, error: &CaughtError) {
    let fields = ipc_failure_toast_fields(error);
    app.toasts.add_toast(NewToast {
        reported: fields.reported,
        ..NewToast::timed(ToastVariant::Error, title, fields.message)
    });
}

/// The board changed, and the file the team shares did not.
fn toast_file_not_saved(app: &SidebarApp, reason: Option<String>) {
    if let Some(reason) = reason {
        let title = t!("Couldn't update kangentic.json");
        app.toasts
            .add_toast(NewToast::timed(ToastVariant::Warning, title, reason));
    }
}

/// Shows a board. Its project is opened first when another one is open.
pub async fn open_board(app: SidebarApp, project_id: String, board_id: String) {
    // Saved first, so that a project opened for it draws this board at once.
    app.configs.set_open_board(&project_id, &board_id);
    if ensure_project_open(&app, &project_id).await {
        app.board.show_board(&board_id);
    }
}

/// Opens the Column Manager for a board, or for the one board a project has.
pub async fn edit_board_columns(app: SidebarApp, project_id: String, board_id: Option<String>) {
    if !ensure_project_open(&app, &project_id).await {
        return;
    }
    // A project opened just now may have no columns in the store yet.
    app.board.load_board().await;
    if !is_open(&app, &project_id) {
        return;
    }
    if let Some(board_id) = board_id {
        app.board.show_board(&board_id);
    }
    app.board.set(|state| state.open_board_manager(None));
}

/// Opens a board that was made a moment ago. Only the core has its columns until the board is read again.
pub async fn show_new_board(app: SidebarApp, project_id: String, board_id: String) {
    app.configs.set_open_board(&project_id, &board_id);
    if !ensure_project_open(&app, &project_id).await {
        return;
    }
    app.board.load_board().await;
    if is_open(&app, &project_id) {
        app.board.show_board(&board_id);
    }
}

/// Makes a board, or a copy of one. Answers its id, or nothing when it was not made.
pub async fn create_board(
    app: SidebarApp,
    project_id: String,
    input: ProjectBoardCreateInput,
) -> Option<String> {
    match app.projects.create_board(&project_id, &input).await {
        Ok(created) => {
            toast_file_not_saved(&app, created.not_saved_reason);
            Some(created.board.id)
        }
        Err(error) => {
            toast_failure(&app, t!("Couldn't create board"), &error);
            None
        }
    }
}

pub async fn rename_board(app: SidebarApp, project_id: String, board_id: String, name: String) {
    // Asked here too, because the core refuses in English.
    let is_taken = {
        let projects = app.projects.get();
        let boards = projects.boards_of(&project_id).unwrap_or_default();
        board_with_name(boards, &name, Some(&board_id)).is_some()
    };
    if is_taken {
        let title = t!("Couldn't rename board");
        let message = board_name_taken_message(js::trim(&name)).show();
        app.toasts
            .add_toast(NewToast::timed(ToastVariant::Error, title, message));
        return;
    }
    let renamed = app.projects.rename_board(&project_id, &board_id, &name);
    match renamed.await {
        Ok(renamed) => toast_file_not_saved(&app, renamed.not_saved_reason),
        Err(error) => toast_failure(&app, t!("Couldn't rename board"), &error),
    }
}

pub async fn reorder_boards(app: SidebarApp, project_id: String, board_ids: Vec<String>) {
    match app.projects.reorder_boards(&project_id, &board_ids).await {
        Ok(reordered) => toast_file_not_saved(&app, reordered.not_saved_reason),
        Err(error) => toast_failure(&app, t!("Couldn't reorder boards"), &error),
    }
}

/// Deletes a board and its tasks. The person confirmed how many.
pub async fn delete_board(app: SidebarApp, project_id: String, board_id: String) {
    match app.projects.delete_board(&project_id, &board_id).await {
        Ok(ProjectBoardDeleteResult::Deleted {
            not_saved_reason, ..
        }) => toast_file_not_saved(&app, not_saved_reason),
        Ok(ProjectBoardDeleteResult::Kept {
            block,
            deleted_task_count,
            ..
        }) => {
            let mut message = board_delete_block_message(&block).show();
            if deleted_task_count > 0 {
                message.push(' ');
                message.push_str(&tasks_already_deleted_message(deleted_task_count).show());
            }
            let title = t!("Couldn't delete board");
            app.toasts
                .add_toast(NewToast::timed(ToastVariant::Error, title, message));
        }
        Err(error) => toast_failure(&app, t!("Couldn't delete board"), &error),
    }
    // One that was refused or failed can still have deleted some of its tasks.
    if is_open(&app, &project_id) {
        app.board.load_board().await;
    }
}
