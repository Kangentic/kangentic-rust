//! What the page loads when it starts, and what it does when the core tells it something: the parts of `App.tsx` and
//! `useProjectSwitchEffect` that one window with one project needs.

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::{board_config, config, tasks};
use kangentic_core_link::Update;
use kangentic_i18n::t;
use kangentic_ui_hooks::session_update_coalescer::ReloadKey;
use kangentic_ui_kit::link::Following;
use kangentic_ui_stores::toasts::{NewToast, ToastStay};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::screen::Screens;

use super::app::App;
use crate::messages::{AppPushes, SentPush};

/// Why no project is open, when one could not be opened.
pub static TROUBLE: GlobalSignal<Option<String>> = Signal::global(|| None);

/// Loads the lists as soon as the core answers, and again when it is another one. It hears as long as what comes
/// back is kept.
pub fn follow(app: &App) -> impl Sized {
    let appearance = app.page.configs.follow_appearance();
    let panels = {
        let sessions = app.page.sessions.clone();
        app.page.board.store().subscribe(move |state, _| {
            sessions.hydrate_detail_view_state_for_tasks(&state.tasks);
        })
    };
    let screens = Screens::here();
    let hearing = app.clone();
    let following: Following = app.core.follow::<AppPushes>(move |update| {
        let _here = screens.enter();
        match update {
            Update::Whole { state, .. } => {
                *TROUBLE.write() = state.trouble;
                load_all(&hearing);
            }
            Update::Change { change, .. } => hear(&hearing, &change),
        }
    });
    (appearance, panels, following)
}

/// Each store starts its own work and tells of a failure where the original does, so none is waited for.
fn load_all(app: &App) {
    let page = &app.page;
    drop(page.configs.load_config());
    drop(page.configs.load_app_version());
    drop(page.configs.load_agent_list(None));
    drop(page.configs.detect_git(None));
    drop(page.projects.load_projects());
    drop(page.projects.load_groups());
    drop(page.projects.load_paused_tasks());
    drop(page.pop_outs.load_open());
    drop(app.updater.load_status());
    drop(page.workflows.load_all_workflows());
    drop(page.sessions.load_browser_offscreen_tasks());
    drop(page.sessions.load_browser_crashed_tasks());
    drop(page.session_replica.sync_queue_snapshot());
    let app = app.clone();
    Screens::here().spawn(async move {
        app.page.projects.load_current().await;
        if let Some(project_id) = app.page.project_id() {
            load_project(&app, project_id).await;
        }
    });
}

/// The lists of the open project, from the core alone.
async fn load_project(app: &App, project_id: String) {
    let page = &app.page;
    page.session_replica.cancel_sync();
    drop(page.board.fetch_open_config_warnings(&project_id));
    drop(page.board.load_board());
    drop(page.board.load_shortcuts());
    drop(page.backlog.load_backlog());
    drop(page.workflows.load_workflows());
    page.session_replica.sync_sessions().await;
    page.configs.project_cache().mark_seen(&project_id);
}

fn hear(app: &App, push: &SentPush) {
    let page = &app.page;
    let is_open = |project_id: &str| page.project_id().as_deref() == Some(project_id);
    if let Some(changed) = push.read::<board_config::OnChanged>() {
        // The board asks about it, unless the person wants to hear no more of it.
        page.board
            .set(|state| state.pending_config_change = Some(changed.project_id));
        if page.configs.get().config.skip_board_config_confirm {
            let board = page.board.clone();
            page.session_updates
                .enqueue_reload(ReloadKey::ApplyConfig, move || drop(board.apply_config_change()));
        }
    } else if let Some(applied) = push.read::<board_config::OnLocalApplied>() {
        if is_open(&applied.project_id) {
            let board = page.board.clone();
            page.session_updates
                .enqueue_reload(ReloadKey::Board, move || drop(board.load_board()));
            drop(page.board.load_shortcuts());
        }
    } else if let Some(told) = push.read::<board_config::OnWarnings>() {
        page.board
            .receive_open_config_warnings(&told.project_id, told.warnings);
    } else if let Some(changed) = push.read::<board_config::OnBoardProfilesChanged>() {
        if is_open(&changed.project_id) {
            drop(page.board.load_board_profiles());
        }
    } else if let Some(failed) = push.read::<config::OnWriteFailed>() {
        page.toasts.add_toast(NewToast {
            stay: ToastStay::Timed {
                duration_ms: Some(12_000.into()),
            },
            ..NewToast::timed(
                ToastVariant::Error,
                t!("Change not saved to disk"),
                failed.message,
            )
        });
    } else if let Some(told) = push.read::<tasks::OnBulkDeleteProgress>() {
        app.window.tell_progress(&told.progress);
    }
}
