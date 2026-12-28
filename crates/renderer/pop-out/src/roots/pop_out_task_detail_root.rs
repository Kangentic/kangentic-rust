use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::pop_out::resolve_surface_title;
use kangentic_shared_types::{PopOutDescriptor, PopOutTaskDetailParams, Task};
use kangentic_ui_kit::icon::STICKY_NOTE;

use super::publish_focused_terminals;
use crate::app::{PopOutApp, TaskWindowLayer, use_pop_out_app};
use crate::pop_out_title_bar::PopOutTitleBar;
use crate::use_pop_out_task_row::use_pop_out_task_row;
use crate::use_task_pop_out_ownership::use_task_pop_out_ownership;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::screen::{SESSIONS, use_effect_on, use_picked, use_shown};
use kangentic_ui_stores_board::sessions::{
    ArtifactsVersion, TaskRequest, find_session_for_task, mounted_shell_pane_ids,
};

/// Puts the task's panels as they were saved, and then as the opener showed them.
fn load_task_view(app: &PopOutApp, task: &Shared<Task>, params: &PopOutTaskDetailParams) {
    let sessions = &app.sessions;
    if sessions.get().hydrated_detail_view_tasks.contains(&task.id) {
        return;
    }
    sessions.set_detail_view_save_project(&params.project_id);
    sessions.hydrate_detail_view_state_for_tasks(std::slice::from_ref(task));
    if let Some(artifact_id) = params.artifact_id.as_ref().filter(|id| !id.is_empty()) {
        sessions.set_artifacts_selected(&task.id, Some(artifact_id));
        if let Some(place) = &params.place {
            sessions.set_artifacts_place(&task.id, place.clone());
        }
        if let Some(version) = &params.version {
            let version = ArtifactsVersion {
                artifact_id: artifact_id.clone(),
                version: Some(version.clone()),
            };
            sessions.set(|state| state.set_artifacts_show_version(&task.id, Some(version)));
        }
    }
    if params.artifacts_view != Some(true) {
        return;
    }
    if !sessions.get().artifacts_open_tasks.contains(&task.id) {
        sessions.toggle_artifacts_open(&task.id);
    }
    let task_id = task.id.clone();
    sessions.set(|state| state.artifacts_view_request = Some(Shared::new(TaskRequest { task_id })));
}

#[component]
pub fn PopOutTaskDetailRoot(params: PopOutTaskDetailParams) -> Element {
    let app = use_pop_out_app();
    let (project_id, task_id) = (params.project_id.clone(), params.task_id.clone());
    let row = use_pop_out_task_row(&project_id, Some(&task_id));
    let view_loaded = use_shown(&SESSIONS, task_id.clone(), |state, task_id| {
        state.hydrated_detail_view_tasks.contains(task_id)
    });
    use_effect_on((row.task.clone(), params.clone()), {
        let app = app.clone();
        move |(task, params)| {
            if let Some(task) = task {
                load_task_view(&app, task, params);
            }
        }
    });
    use_task_pop_out_ownership(&project_id, &task_id, view_loaded);
    let windows = app.windows.clone();
    let is_mounted = use_picked((), move |()| windows.has_task_window());
    use_effect_on((), {
        let app = app.clone();
        move |()| {
            let sessions = app.sessions.clone();
            app.page
                .on_before_unload(Box::new(move || sessions.flush_all_detail_view_saves()))
        }
    });
    // The task's agent, and the terminals of its panes.
    let shown = use_shown(&SESSIONS, task_id, |state, task_id| {
        let agent =
            find_session_for_task(&state.sessions, task_id).map(|session| session.id.clone());
        (agent, mounted_shell_pane_ids(state))
    });
    use_effect_on(shown, {
        let app = app.clone();
        move |(agent, shells)| {
            let mut focused = shells.clone();
            if let Some(agent) = agent
                .as_ref()
                .filter(|id| !id.is_empty() && !shells.contains(id))
            {
                focused.push(agent.clone());
            }
            publish_focused_terminals(&app, focused);
        }
    });
    let request_close = {
        let app = app.clone();
        use_callback(move |()| app.close_this_window())
    };
    if !is_mounted {
        let title = resolve_surface_title(&PopOutDescriptor::TaskDetail(params)).show();
        return rsx! {
            PopOutTitleBar { icon: STICKY_NOTE, title }
            if row.is_loading || row.task.is_some() {
                {app.screens.centered_spinner(None, Some("popout-task-loading"))}
            } else {
                div {
                    class: "flex flex-1 items-center justify-center text-sm text-fg-disabled",
                    "data-testid": "popout-task-gone",
                    {t!("This task is no longer on the board")}
                }
            }
        };
    }
    let layer = app.screens.task_window_layer(TaskWindowLayer {
        portal_host_id: "task-pop-out-layer-root",
        overlay_test_id: "task-pop-out-overlay",
        overlay_class: "absolute inset-0",
        owns_os_window: true,
        request_close,
    });
    rsx! {
        div { class: "relative flex-1 min-h-0", "data-testid": "popout-task-detail", {layer} }
    }
}
