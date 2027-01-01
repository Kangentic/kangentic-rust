//! Leaves the Workflows page for the board of a project.

use kangentic_ui_stores::projects::OpenProjectOutcome;
use kangentic_ui_stores_board::board::BoardView;

use crate::app::WorkflowsApp;

/// Shows the board of a project, and opens a task there when one is named. A task of another project opens once
/// that project has.
pub fn show_project_board(app: &WorkflowsApp, project_id: &str, task_id: Option<&str>) {
    let board = &app.board;
    board.workflows_page.close();
    board.board.set_active_view(BoardView::Board);
    let task_id = task_id.filter(|id| !id.is_empty());
    if board.project_id().as_deref() == Some(project_id) {
        if let Some(task_id) = task_id {
            board.open_detail(task_id, false);
        }
        return;
    }
    if let Some(task_id) = task_id {
        let pending = Some(task_id.to_owned());
        board
            .sessions
            .set(|state| state.pending_open_task_id = pending);
    }
    let opened = board.projects.open_project(project_id);
    let sessions = board.sessions.clone();
    let has_task = task_id.is_some();
    drop(board.start(async move {
        if opened.await != OpenProjectOutcome::Opened && has_task {
            sessions.set(|state| state.pending_open_task_id = None);
        }
    }));
}
