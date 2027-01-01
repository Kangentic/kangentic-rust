use kangentic_shared_types::PopOutTaskDetailParams;
use kangentic_ui_utils_board::browser::agent_pane_open::{BrowserPanes, apply_agent_pane_open};
use kangentic_window_api::messages::{browser, local_artifacts, monitor, sessions, tasks};

use super::command_terminal_surface::{follow_activity, follow_first_output};
use super::monitor_surface::{follow_artifact_work, follow_queue, follow_watched_workflows};
use super::{
    follow_agent_list, follow_browser_panes, follow_exits, follow_sessions, load_browser_panes,
};
use crate::app::PopOutApp;
use kangentic_ui_stores_board::screen::Life;
use kangentic_ui_stores_board::sessions::BrowserOpenOptions;

/// Closes the task as its own close button does. That closes the window too.
pub(crate) fn close_task(app: &PopOutApp) {
    match app.windows.first_task_window() {
        Some(window_id) => app.windows.request_window_close(&window_id),
        None => app.close_this_window(),
    }
}

/// Each task's Browser pane, by the session store.
struct Panes<'a>(&'a PopOutApp);

impl BrowserPanes for Panes<'_> {
    fn is_browser_open(&self, owner_key: &str) -> bool {
        self.0.sessions.get().browser_open_tasks.contains(owner_key)
    }

    fn set_browser_open(&self, owner_key: &str, open: bool, hold: bool) {
        let options = BrowserOpenOptions {
            hold,
            ..BrowserOpenOptions::default()
        };
        self.0.sessions.set_browser_open(owner_key, open, &options);
    }
}

pub(crate) fn bootstrap(app: &PopOutApp, params: &PopOutTaskDetailParams, life: &Life) {
    app.stores.open_monitor();
    load(app);
    follow_agent_list(app, life);
    let window = app.clone();
    app.hear(life, move |changed: monitor::OnChanged| {
        window.stores.apply_monitor_snapshot(changed.snapshot);
    });
    follow_watched_workflows(app, life);
    let (window, task_id) = (app.clone(), params.task_id.clone());
    app.hear(life, move |changed: local_artifacts::OnChanged| {
        if changed.event.task_id == task_id {
            window.stores.handle_artifacts_changed(&changed.event);
        }
    });
    follow_artifact_work(app, life);
    // The owner stays on the canvas, so the window it is in says what this task's agent changed.
    let (window, task_id) = (app.clone(), params.task_id.clone());
    app.hear(
        life,
        move |changed: local_artifacts::OnDesignGuideChanged| {
            if changed.event.task_id.as_ref() == Some(&task_id) {
                window.stores.show_design_guide_toast(&changed.event);
            }
        },
    );
    follow_sessions(app, life);
    follow_exits(app, life, true);
    follow_first_output(app, life);
    follow_activity(app, life);
    let window = app.clone();
    app.hear(life, move |usage: sessions::OnUsage| {
        window.stores.enqueue_usage(&usage.session_id, usage.data);
    });
    let window = app.clone();
    app.hear(life, move |event: sessions::OnEvent| {
        window.stores.enqueue_event(&event.session_id, event.event);
    });
    let window = app.clone();
    app.hear(life, move |trail: sessions::OnMessageTrail| {
        window.enqueue(move |app| {
            app.stores
                .update_message_trail(&trail.session_id, trail.entries)
        });
    });
    follow_queue(app, life);
    let window = app.clone();
    app.hear(life, move |progress: tasks::OnSpawnProgress| {
        window.enqueue(move |app| {
            app.stores
                .set_spawn_progress(&progress.task_id, progress.label.as_deref());
        });
    });
    follow_browser_panes(app, life);
    follow_pane_requests(app, params, life);
}

/// What the original does again after a live update of its code, and does here as it starts.
fn load(app: &PopOutApp) {
    let stores = &app.stores;
    stores.load_projects();
    drop(stores.load_config());
    drop(stores.load_agent_list());
    stores.load_monitor_snapshot();
    drop(stores.sync_sessions());
    stores.sync_queue_snapshot();
    load_browser_panes(app);
    stores.load_known_artifact_tasks();
    if stores.has_watched_workflows() {
        stores.load_all_workflows();
    }
    stores.load_watched_workflows();
}

/// An agent opens or closes the task's Browser pane.
fn follow_pane_requests(app: &PopOutApp, params: &PopOutTaskDetailParams, life: &Life) {
    let (window, task) = (app.clone(), params.clone());
    app.hear(life, move |open: browser::OnPaneOpenRequest| {
        if open.project_id == task.project_id && open.task_id == task.task_id {
            apply_agent_pane_open(&task.task_id, open.purpose, &Panes(&window));
            window
                .sessions
                .set(|state| state.refresh_browser_url(&task.task_id));
        }
    });
    let (window, task) = (app.clone(), params.clone());
    app.hear(life, move |close: browser::OnPaneCloseRequest| {
        if close.project_id == task.project_id && close.task_ids.contains(&task.task_id) {
            let options = BrowserOpenOptions {
                project_id: Some(task.project_id.clone()),
                ..BrowserOpenOptions::default()
            };
            window
                .sessions
                .set_browser_open(&task.task_id, false, &options);
        }
    });
}
