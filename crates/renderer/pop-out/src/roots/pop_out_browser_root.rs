use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::browser::OnNavigateRequest;
use kangentic_i18n::t;
use kangentic_shared_domain::browser::parse_command_terminal_browser_owner;
use kangentic_shared_domain::git::resolve_project_root;
use kangentic_shared_domain::sessions::find_live_command_terminal_session;
use kangentic_shared_types::PopOutTaskParams;

use crate::app::{BrowserPane, use_pop_out_app};
use crate::use_pop_out_task_row::use_pop_out_task_row;
use kangentic_ui_stores_board::screen::{Life, SESSIONS, use_effect_on, use_shown};
use kangentic_ui_stores_board::sessions::find_session_for_task;

#[component]
pub fn PopOutBrowserRoot(params: PopOutTaskParams) -> Element {
    let app = use_pop_out_app();
    let PopOutTaskParams {
        task_id,
        project_id,
    } = params;
    let is_command_terminal = parse_command_terminal_browser_owner(&task_id).is_some();
    let row = use_pop_out_task_row(
        &project_id,
        (!is_command_terminal).then_some(task_id.as_str()),
    );
    let session_id = use_shown(&SESSIONS, task_id.clone(), |state, task_id| {
        if parse_command_terminal_browser_owner(task_id).is_some() {
            return None;
        }
        Some(find_session_for_task(&state.sessions, task_id)?.id.clone())
    });
    let terminal_session = use_shown(&SESSIONS, task_id.clone(), |state, owner_key| {
        let owner = parse_command_terminal_browser_owner(owner_key)?;
        find_live_command_terminal_session(&state.sessions, owner.project_id, owner.slot).cloned()
    });
    let mut sessions_synced = use_signal(|| false);
    use_effect_on((), {
        let app = app.clone();
        move |()| {
            let life = Life::default();
            let synced = app.stores.sync_sessions();
            let (window, lives) = (app.clone(), life.clone());
            drop(app.start(async move {
                if let Err(error) = synced.await {
                    tracing::warn!(error = error.message, "the sessions could not be read");
                    window.report("browser_boot", &error);
                }
                if !lives.is_over() {
                    sessions_synced.set(true);
                }
            }));
            life.end_on_drop()
        }
    });
    use_effect_on(task_id.clone(), {
        let app = app.clone();
        move |owner_key| {
            let life = Life::default();
            let (window, owner_key) = (app.clone(), owner_key.clone());
            app.hear(&life, move |request: OnNavigateRequest| {
                if request.owner_key == owner_key {
                    window
                        .sessions
                        .request_browser_navigate(&owner_key, &request.url);
                }
            });
            life.end_on_drop()
        }
    });
    if let Some(session) = terminal_session {
        return app.screens.browser_pane(BrowserPane {
            session_id: session.id.clone(),
            task_id,
            cwd: resolve_project_root(&session.cwd).to_owned(),
            project_id,
        });
    }
    if let (Some(task), Some(session_id), Some(project_path)) = (
        row.task,
        session_id.filter(|id| !id.is_empty()),
        row.project_path.filter(|path| !path.is_empty()),
    ) {
        return app.screens.browser_pane(BrowserPane {
            session_id,
            task_id: task.id.clone(),
            cwd: task.worktree_path.clone().unwrap_or(project_path),
            project_id,
        });
    }
    if row.is_loading || !sessions_synced() {
        return app
            .screens
            .centered_spinner(None, Some("popout-browser-loading"));
    }
    rsx! {
        div { class: "flex items-center justify-center h-full text-sm text-fg-disabled",
            {t!("No active session for this task")}
        }
    }
}
