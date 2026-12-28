use std::collections::HashSet;

use kangentic_artifact_viewer::bridge::messages::monitor;
use kangentic_shared_domain::pop_out::{
    parse_pop_out_instance_key, parse_project_pop_out_instance_key,
    shell_pane_owner_from_pop_out_params,
};
use kangentic_shared_types::{PopOutKind, PopOutTaskParams};

use super::app::PopOutApp;
use kangentic_ui_stores_board::sessions::{
    select_live_command_terminal_slots, shell_pane_entity_id,
};

/// Takes in which windows are open now, and brings what a closed one showed back into this window.
pub fn receive_pop_out_open_set(app: &PopOutApp, open_instance_keys: Vec<String>) {
    let previous = app.stores.open_pop_outs();
    app.stores.set_open_pop_outs(open_instance_keys.clone());
    for key in open_instance_keys
        .iter()
        .filter(|key| !previous.contains(*key))
    {
        if let Some((PopOutKind::CommandTerminal, project_id)) =
            parse_project_pop_out_instance_key(key)
            && is_current_project(app, project_id)
        {
            app.sessions.set(|state| state.command_bar_visible = false);
        }
    }
    let still_open: HashSet<&String> = open_instance_keys.iter().collect();
    for key in previous.iter().filter(|key| !still_open.contains(key)) {
        if let Some((PopOutKind::CommandTerminal, project_id)) =
            parse_project_pop_out_instance_key(key)
        {
            bring_command_terminal_back(app, project_id);
            continue;
        }
        let Some(closed) = parse_pop_out_instance_key(key) else {
            continue;
        };
        match closed.kind {
            PopOutKind::Shell => {
                let owner = shell_pane_owner_from_pop_out_params(&PopOutTaskParams {
                    task_id: closed.task_id.to_owned(),
                    project_id: closed.project_id.to_owned(),
                });
                let entity_id = shell_pane_entity_id(closed.project_id, &owner);
                app.sessions
                    .set(|state| state.set_shell_open(&entity_id, false));
            }
            PopOutKind::TaskDetail => read_back_task_view(app, closed.project_id, closed.task_id),
            PopOutKind::Changes => {
                app.sessions
                    .set_changes_open(closed.task_id, false, Some(closed.project_id));
            }
            _ => {}
        }
    }
}

/// The closed window saved how the task's panels stood.
fn read_back_task_view(app: &PopOutApp, project_id: &str, task_id: &str) {
    let task_id = task_id.to_owned();
    let bundle = app.ask(monitor::GetTaskDetail {
        project_id: project_id.to_owned(),
        task_id: task_id.clone(),
    });
    let window = app.clone();
    drop(app.start(async move {
        match bundle.await {
            Ok(bundle) => {
                let task = bundle.map(|bundle| bundle.task.into());
                window
                    .sessions
                    .reload_detail_view_state(&task_id, task.as_ref());
            }
            Err(error) => window.report("read_back_task_view", &error),
        }
    }));
}

fn is_current_project(app: &PopOutApp, project_id: &str) -> bool {
    app.stores.current_project_id().as_deref() == Some(project_id)
}

fn bring_command_terminal_back(app: &PopOutApp, project_id: &str) {
    let sessions = &app.sessions.get().sessions;
    if is_current_project(app, project_id)
        && !select_live_command_terminal_slots(sessions, Some(project_id)).is_empty()
    {
        app.sessions
            .set(|state| state.pending_open_command_terminal = true);
    }
}
