use kangentic_artifact_viewer::bridge::messages::{sessions, workflows};
use kangentic_shared_types::PopOutWorkflowsParams;

use super::monitor_surface::follow_queue;
use super::{follow_agent_list, follow_browser_panes, load_browser_panes};
use crate::app::PopOutApp;
use kangentic_ui_stores_board::screen::Life;

pub(crate) fn bootstrap(app: &PopOutApp, params: &PopOutWorkflowsParams, life: &Life) {
    let stores = &app.stores;
    stores.load_projects();
    stores.load_all_workflows();
    drop(stores.sync_sessions());
    stores.sync_queue_snapshot();
    load_browser_panes(app);
    drop(stores.load_agent_list());
    let named = |id: &Option<String>| id.clone().filter(|id| !id.is_empty());
    match (named(&params.home_project_id), named(&params.workflow_id)) {
        (Some(home_project_id), Some(workflow_id)) => {
            stores.open_workflow(&home_project_id, &workflow_id)
        }
        _ => stores.open_workflows_page(),
    }

    let window = app.clone();
    app.hear(life, move |changed: workflows::OnChanged| {
        window.stores.handle_workflow_changed(&changed.event);
    });
    follow_agent_list(app, life);
    let window = app.clone();
    app.hear(life, move |_: sessions::OnStatus| {
        drop(window.stores.sync_sessions())
    });
    let window = app.clone();
    app.hear(life, move |removed: sessions::OnRemoved| {
        window.stores.remove_session(&removed.session_id);
    });
    let window = app.clone();
    app.hear(life, move |activity: sessions::OnActivity| {
        window
            .stores
            .update_activity(&activity.session_id, activity.state, activity.reason);
    });
    let window = app.clone();
    app.hear(life, move |first: sessions::OnFirstOutput| {
        window.stores.mark_first_output(&first.session_id);
    });
    follow_queue(app, life);
    let window = app.clone();
    app.hear(life, move |trail: sessions::OnMessageTrail| {
        window
            .stores
            .update_message_trail(&trail.session_id, trail.entries);
    });
    follow_browser_panes(app, life);
}
