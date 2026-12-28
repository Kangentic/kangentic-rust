//! Opens and closes the monitor's task windows when the main process says so, and tells it which are open. A task is
//! open in one place only, and the main process decides where.

use kangentic_artifact_viewer::bridge::messages::task_detail_ownership::{
    OnCloseHere, OnOpenHere, RequestOpen,
};
use kangentic_i18n::t;
use kangentic_shared_types::{
    TaskDetailDestination, TaskDetailHost, TaskDetailOwnershipSyncOwnedEntry as OwnedDetail,
};
use kangentic_ui_stores_board::screen::{Screens, use_effect_on};
use kangentic_ui_window_manager::bridge::use_detail_ownership_sync::{
    DetailOwnership, use_detail_ownership_sync,
};
use kangentic_ui_window_manager::store::monitor_anchor::{
    monitor_detail_anchor, parse_monitor_anchor,
};
use kangentic_ui_window_manager::store::window_store::OpenWindow;
use kangentic_ui_window_manager::{WindowContentKind, WindowManager, use_windows_app};

use crate::terminals_page::{TerminalsPage, use_terminals_page};

/// Asks the main process to open a task in the monitor. The rows and their menu both do it with this.
///
/// How a window opens does not concern the main process. So whether it opens to be edited is kept here, until the
/// window opens or it is clear that none will.
pub fn request_monitor_detail(
    page: &TerminalsPage,
    project_id: &str,
    task_id: &str,
    initial_edit: bool,
) {
    let anchor = monitor_detail_anchor(project_id, task_id);
    if initial_edit {
        page.open_for_edit(&anchor);
        // For a window that is open already.
        page.session_replica.request_task_edit(task_id);
    } else {
        page.session_replica
            .resume_on_open(task_id, Some(project_id));
    }
    let destination = page.ask(RequestOpen {
        project_id: project_id.to_owned(),
        task_id: task_id.to_owned(),
        host: TaskDetailHost::Monitor,
    });
    let asked = page.clone();
    drop(page.start(async move {
        match destination.await {
            Ok(TaskDetailDestination::FocusedExisting { .. }) => {
                asked.take_open_for_edit(&anchor);
            }
            Ok(TaskDetailDestination::OpenHere { .. }) => {}
            Err(error) => {
                asked.take_open_for_edit(&anchor);
                tracing::error!(
                    error = error.message,
                    "[monitor] Failed to open task detail"
                );
            }
        }
    }));
}

fn window_of(manager: &WindowManager, anchor: &str) -> Option<String> {
    let state = manager.get();
    let mut windows = state.windows.values();
    windows
        .find(|window| window.anchor == anchor)
        .map(|window| window.id.clone())
}

/// Call it once, where the page is and not inside the monitor: its windows are still there when it is closed.
pub fn use_monitor_detail_ownership() {
    let (page, app) = (use_terminals_page(), use_windows_app());
    let screens = Screens::here();
    use_effect_on((), {
        let app = app.clone();
        move |()| {
            let manager = app.layers.monitor.clone();
            app.hear(move |push: OnOpenHere| {
                if push.host != TaskDetailHost::Monitor {
                    return;
                }
                let _screens = screens.enter();
                let anchor = monitor_detail_anchor(&push.project_id, &push.task_id);
                // Taken also when the window is there already, or the next one would open to be edited.
                let initial_edit = page.take_open_for_edit(&anchor);
                if let Some(id) = window_of(&manager, &anchor) {
                    manager.focus_window(&id);
                    return;
                }
                manager.open_window(OpenWindow {
                    kind: Some(WindowContentKind::TaskDetail),
                    anchor,
                    // The window shows the real one once it has read the task.
                    title: t!("Task"),
                    initial_edit,
                    // A window that grows as it comes has its terminal measure a size it does not keep.
                    skip_enter_animation: true,
                    ..OpenWindow::default()
                });
            })
        }
    });
    let screens = Screens::here();
    use_effect_on((), {
        let app = app.clone();
        move |()| {
            let manager = app.layers.monitor.clone();
            app.hear(move |push: OnCloseHere| {
                if push.host != TaskDetailHost::Monitor {
                    return;
                }
                let _screens = screens.enter();
                let anchor = monitor_detail_anchor(&push.project_id, &push.task_id);
                if let Some(id) = window_of(&manager, &anchor) {
                    manager.close_window(&id);
                }
            })
        }
    });
    let manager = app.layers.monitor.clone();
    let ownership = DetailOwnership::new(manager, TaskDetailHost::Monitor, |anchor| {
        parse_monitor_anchor(anchor).map(|task| OwnedDetail {
            project_id: task.project_id.to_owned(),
            task_id: task.task_id.to_owned(),
        })
    });
    use_detail_ownership_sync(&app, ownership);
}
