//! Opens the window of a task over the Workflows page, once the main process says that this page shows it.

use kangentic_artifact_viewer::bridge::messages::task_detail_ownership::{
    OnCloseHere, OnOpenHere, RequestOpen,
};
use kangentic_i18n::t;
use kangentic_shared_types::{
    TaskDetailDestination, TaskDetailHost, TaskDetailOwnershipSyncOwnedEntry as OwnedDetail,
};
use kangentic_ui_hooks::reactive::use_effect_with;
use kangentic_ui_stores::workflows_page::WorkflowsPageView;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_window_manager::bridge::use_detail_ownership_sync::{
    DetailOwnership, use_detail_ownership_sync,
};
use kangentic_ui_window_manager::store::monitor_anchor::{
    monitor_detail_anchor, parse_monitor_anchor,
};
use kangentic_ui_window_manager::{OpenWindow, WindowContentKind, WindowsApp, use_windows_app};

use crate::app::{WorkflowsApp, use_workflows_app};

/// Asks for a task's window. The main process answers with which window of the app shows it.
pub fn request_workflows_detail(
    app: &WorkflowsApp,
    project_id: &str,
    task_id: &str,
    initial_edit: bool,
) {
    let anchor = monitor_detail_anchor(project_id, task_id);
    if initial_edit {
        app.pending_edits().borrow_mut().insert(anchor.clone());
        app.board.session_replica.request_task_edit(task_id);
    } else {
        app.board
            .session_replica
            .resume_on_open(task_id, Some(project_id));
    }
    let answer = app.board.ask(RequestOpen {
        project_id: project_id.to_owned(),
        task_id: task_id.to_owned(),
        host: TaskDetailHost::Workflows,
    });
    let asker = app.clone();
    drop(app.board.start(async move {
        match answer.await {
            Ok(TaskDetailDestination::OpenHere { .. }) => {}
            Ok(TaskDetailDestination::FocusedExisting { .. }) => {
                asker.pending_edits().borrow_mut().remove(&anchor);
            }
            Err(error) => {
                asker.pending_edits().borrow_mut().remove(&anchor);
                tracing::error!(error = error.message, "a task's window did not open");
            }
        }
    }));
}

fn window_of(app: &WorkflowsApp, anchor: &str) -> Option<String> {
    let state = app.windows.get();
    let mut windows = state.windows.values();
    let window = windows.find(|window| window.anchor == anchor);
    window.map(|window| window.id.clone())
}

fn open_here(app: &WorkflowsApp, project_id: &str, task_id: &str) {
    let page = app.board.workflows_page.get();
    if !page.page_open || !matches!(page.view, WorkflowsPageView::Workflow { .. }) {
        return;
    }
    let anchor = monitor_detail_anchor(project_id, task_id);
    let initial_edit = app.pending_edits().borrow_mut().remove(&anchor);
    if let Some(id) = window_of(app, &anchor) {
        app.windows.focus_window(&id);
        return;
    }
    app.windows.open_window(OpenWindow {
        kind: Some(WindowContentKind::TaskDetail),
        anchor,
        title: t!("Task"),
        initial_edit,
        skip_enter_animation: true,
        ..OpenWindow::default()
    });
}

/// Hears which tasks this page opens and closes, until what comes back is dropped. The board and the Agent Monitor
/// of this window hear the same messages, each with their own name in them.
fn follow(app: &WorkflowsApp, windows: &WindowsApp) -> Subscription {
    let page = app.clone();
    let opens = windows.hear(move |open: OnOpenHere| {
        if open.host == TaskDetailHost::Workflows {
            open_here(&page, &open.project_id, &open.task_id);
        }
    });
    let page = app.clone();
    let closes = windows.hear(move |close: OnCloseHere| {
        if close.host != TaskDetailHost::Workflows {
            return;
        }
        let anchor = monitor_detail_anchor(&close.project_id, &close.task_id);
        if let Some(id) = window_of(&page, &anchor) {
            page.windows.close_window(&id);
        }
    });
    Subscription::new(move || drop((opens, closes)))
}

/// Call it where the page is, not inside the layer of its windows.
pub fn use_workflows_detail_ownership() {
    let app = use_workflows_app();
    let windows = use_windows_app();
    let ownership =
        DetailOwnership::new(app.windows.clone(), TaskDetailHost::Workflows, |anchor| {
            parse_monitor_anchor(anchor).map(|detail| OwnedDetail {
                project_id: detail.project_id.to_owned(),
                task_id: detail.task_id.to_owned(),
            })
        });
    let hears = windows.clone();
    use_effect_with((), move |()| Some(follow(&app, &hears)));
    use_detail_ownership_sync(&windows, ownership);
}
