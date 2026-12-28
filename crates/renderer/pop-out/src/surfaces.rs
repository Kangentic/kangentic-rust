//! How each kind of window starts. The changes of the settings and the graphics status come from
//! [`use_pop_out_bootstrap`](super::use_pop_out_bootstrap).

use kangentic_artifact_viewer::bridge::messages::{agents, browser, sessions};
use kangentic_shared_types::SessionStatus;

use super::app::PopOutApp;
use kangentic_ui_stores_board::screen::Life;

pub(super) mod browser_surface;
pub(super) mod changes_surface;
pub(super) mod command_terminal_surface;
pub(super) mod knowledge_graph_surface;
pub(super) mod monitor_surface;
pub(super) mod shell_surface;
pub(super) mod stats_surface;
pub(super) mod task_detail_surface;
pub(super) mod workflows_surface;

fn follow_agent_list(app: &PopOutApp, life: &Life) {
    let window = app.clone();
    app.hear(life, move |_: agents::OnListChanged| {
        drop(window.stores.load_agent_list())
    });
}

/// Keeps the list of sessions as the main process has it.
fn follow_sessions(app: &PopOutApp, life: &Life) {
    let window = app.clone();
    app.hear(life, move |changed: sessions::OnStatus| {
        window.enqueue(|app| app.stores.upsert_session(&changed.session.into()));
    });
    let window = app.clone();
    app.hear(life, move |removed: sessions::OnRemoved| {
        window.enqueue(move |app| app.stores.remove_session(&removed.session_id));
    });
}

fn follow_exits(app: &PopOutApp, life: &Life, skips_suspended: bool) {
    let window = app.clone();
    app.hear(life, move |exit: sessions::OnExit| {
        let is_suspended = || {
            let state = window.sessions.get();
            let session = state
                .sessions
                .iter()
                .find(|session| session.id == exit.session_id);
            session.is_some_and(|session| session.status == SessionStatus::Suspended)
        };
        if exit.intentional != Some(true) && !(skips_suspended && is_suspended()) {
            window
                .stores
                .mark_session_exited(&exit.session_id, exit.exit_code);
        }
    });
}

/// Loads which Browser panes have no window, and which crashed.
fn load_browser_panes(app: &PopOutApp) {
    drop(app.sessions.load_browser_offscreen_tasks());
    drop(app.sessions.load_browser_crashed_tasks());
}

/// Keeps up to date what [`load_browser_panes`] loads.
fn follow_browser_panes(app: &PopOutApp, life: &Life) {
    let window = app.clone();
    app.hear(life, move |offscreen: browser::OnOffscreenSurfaces| {
        window
            .sessions
            .set(|state| state.set_browser_offscreen_tasks(offscreen.surfaces));
    });
    let window = app.clone();
    app.hear(life, move |crashed: browser::OnCrashedSurfaces| {
        window
            .sessions
            .set(|state| state.set_browser_crashed_tasks(crashed.surfaces));
    });
}
