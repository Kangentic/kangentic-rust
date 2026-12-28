use std::cell::RefCell;

use kangentic_artifact_viewer::bridge::messages::{local_artifacts, monitor, sessions, workflows};

use super::{follow_agent_list, follow_browser_panes, load_browser_panes};
use crate::app::PopOutApp;
use kangentic_ui_stores_board::screen::{Life, Screens};

pub(crate) fn bootstrap(app: &PopOutApp, life: &Life) {
    let view = app.stores.config().monitor.clone();
    app.stores.hydrate_monitor_view(&view);
    app.stores.open_monitor();
    drop(app.stores.sync_sessions());
    drop(app.stores.load_agent_list());
    follow_agent_list(app, life);
    let window = app.clone();
    app.hear(life, move |activity: sessions::OnActivity| {
        window
            .stores
            .apply_monitor_activity(&activity.session_id, activity.state, activity.reason);
    });
    let window = app.clone();
    app.hear(life, move |trail: sessions::OnMessageTrail| {
        window
            .stores
            .update_message_trail(&trail.session_id, trail.entries);
    });
    let window = app.clone();
    app.hear(life, move |first: sessions::OnFirstOutput| {
        window.stores.mark_first_output(&first.session_id);
    });
    app.stores.sync_queue_snapshot();
    follow_queue(app, life);
    let window = app.clone();
    app.hear(life, move |changed: monitor::OnChanged| {
        window.stores.apply_monitor_snapshot(changed.snapshot);
        drop(window.stores.sync_sessions());
    });
    load_browser_panes(app);
    follow_browser_panes(app, life);
    let window = app.clone();
    app.hear(life, move |changed: local_artifacts::OnChanged| {
        window.stores.handle_artifacts_changed(&changed.event);
    });
    follow_artifact_work(app, life);
    follow_watched_workflows(app, life);

    let window = app.clone();
    let (shown, screens) = (RefCell::new(view), Screens::here());
    life.keep(app.stores.on_config_change(Box::new(move || {
        let _screens = screens.enter();
        let view = window.stores.config().monitor.clone();
        let previous = shown.replace(view.clone());
        if view != previous {
            window.stores.hydrate_monitor_view(&view);
        }
    })));
}

pub(super) fn follow_queue(app: &PopOutApp, life: &Life) {
    let window = app.clone();
    app.hear(life, move |changed: sessions::OnQueueChanged| {
        window.stores.set_queue_snapshot(changed.snapshot);
    });
}

/// Hears when an artifact was published or built.
pub(super) fn follow_artifact_work(app: &PopOutApp, life: &Life) {
    let window = app.clone();
    app.hear(life, move |ended: local_artifacts::OnPublishEnded| {
        window.stores.apply_publish_ended(&ended.event);
    });
    let window = app.clone();
    app.hear(life, move |ended: local_artifacts::OnBuildEnded| {
        window.stores.apply_build_ended(&ended.event);
    });
}

pub(super) fn follow_watched_workflows(app: &PopOutApp, life: &Life) {
    let window = app.clone();
    app.hear(life, move |changed: workflows::OnChanged| {
        if window
            .stores
            .is_workflow_watched(&changed.event.workflow_id)
        {
            window.stores.handle_workflow_changed(&changed.event);
        }
    });
}
