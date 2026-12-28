use kangentic_artifact_viewer::bridge::messages::{pop_out, sessions};
use kangentic_shared_types::PopOutProjectParams;

use super::{
    follow_agent_list, follow_browser_panes, follow_exits, follow_sessions, load_browser_panes,
};
use crate::app::PopOutApp;
use kangentic_ui_stores_board::screen::Life;

pub(crate) fn bootstrap(app: &PopOutApp, params: &PopOutProjectParams, life: &Life) {
    let (window, project_id) = (app.clone(), params.project_id.clone());
    app.hear(life, move |reveal: pop_out::OnCommandTerminalReveal| {
        if reveal.session.project_id == project_id {
            window
                .sessions
                .request_command_terminal_reveal(&reveal.session.into());
        }
    });
    follow_sessions(app, life);
    follow_exits(app, life, true);
    follow_first_output(app, life);
    let window = app.clone();
    app.hear(life, move |usage: sessions::OnUsage| {
        window.stores.enqueue_usage(&usage.session_id, usage.data);
    });
    follow_activity(app, life);
    follow_agent_list(app, life);
    load_browser_panes(app);
    follow_browser_panes(app, life);
}

pub(super) fn follow_first_output(app: &PopOutApp, life: &Life) {
    let window = app.clone();
    app.hear(life, move |first: sessions::OnFirstOutput| {
        window.enqueue(move |app| app.stores.mark_first_output(&first.session_id));
    });
}

pub(super) fn follow_activity(app: &PopOutApp, life: &Life) {
    let window = app.clone();
    app.hear(life, move |activity: sessions::OnActivity| {
        window.enqueue(move |app| {
            app.stores
                .update_activity(&activity.session_id, activity.state, activity.reason);
        });
    });
}
