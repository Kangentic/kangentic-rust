use kangentic_artifact_viewer::bridge::messages::task_detail_ownership::{
    OnCloseHere, OnOpenHere, RequestOpen,
};
use kangentic_i18n::t;
use kangentic_shared_types::TaskDetailHost;

use super::app::{PopOutApp, use_pop_out_app};
use kangentic_ui_stores_board::screen::{Life, use_effect_on};

fn mount_task(app: &PopOutApp, project_id: &str, task_id: &str) {
    let anchor = app.windows.task_anchor(project_id, task_id);
    if app.windows.is_anchor_open(&anchor) {
        return;
    }
    let window_id = app.windows.open_task_window(&anchor, &t!("Task"));
    app.windows.maximize_task_window(&window_id);
}

/// Shows the task once the main process gives it to this window, and closes the window when it takes the task
/// back. It asks for the task when `ready`.
pub(super) fn use_task_pop_out_ownership(project_id: &str, task_id: &str, ready: bool) {
    let app = use_pop_out_app();
    let task = (project_id.to_owned(), task_id.to_owned());
    use_effect_on(task.clone(), {
        let app = app.clone();
        move |task| {
            let life = Life::default();
            let is_here = {
                let (own_project, own_task) = task.clone();
                move |host: &TaskDetailHost, project_id: &str, task_id: &str| {
                    *host == TaskDetailHost::TaskPopOut
                        && own_project == project_id
                        && own_task == task_id
                }
            };
            let (window, opens_here) = (app.clone(), is_here.clone());
            app.hear(&life, move |open: OnOpenHere| {
                if opens_here(&open.host, &open.project_id, &open.task_id) {
                    mount_task(&window, &open.project_id, &open.task_id);
                }
            });
            let window = app.clone();
            app.hear(&life, move |close: OnCloseHere| {
                if is_here(&close.host, &close.project_id, &close.task_id) {
                    window.close_this_window();
                }
            });
            life.end_on_drop()
        }
    });
    use_effect_on((ready, task), {
        let app = app.clone();
        move |(ready, (project_id, task_id))| {
            if !ready {
                return;
            }
            let (project_id, task_id) = (project_id.clone(), task_id.clone());
            let answer = app.ask(RequestOpen {
                project_id: project_id.clone(),
                task_id: task_id.clone(),
                host: TaskDetailHost::TaskPopOut,
            });
            let window = app.clone();
            drop(app.start(async move {
                if let Err(error) = answer.await {
                    tracing::error!(error = error.message, "the task could not be asked for");
                    mount_task(&window, &project_id, &task_id);
                }
            }));
        }
    });
    app.windows.use_task_pop_out_sync();
}
