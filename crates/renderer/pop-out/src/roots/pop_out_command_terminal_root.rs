use dioxus::prelude::*;
use futures_util::future::try_join3;
use kangentic_artifact_viewer::bridge::messages::projects;
use kangentic_artifact_viewer::bridge::messages::sessions::WaitForCommandTerminalRestore;
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::PopOutProjectParams;

use super::publish_focused_terminals;
use crate::app::{PopOutApp, use_pop_out_app};
use kangentic_ui_stores_board::screen::{Life, SESSIONS, use_effect_on, use_picked};
use kangentic_ui_stores_board::sessions::{mounted_shell_pane_ids, transient_key};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoadState {
    Loading,
    Ready,
    Missing,
    Failed,
}

/// Opens the project in this window, and loads its terminals. `None` when the window went away meanwhile.
async fn seed(
    app: &PopOutApp,
    project_id: String,
    life: &Life,
) -> Result<Option<LoadState>, CaughtError> {
    let projects = app.ask(projects::List {}).await?;
    if life.is_over() {
        return Ok(None);
    }
    let Some(project) = projects
        .into_iter()
        .find(|project| project.id == project_id)
    else {
        return Ok(Some(LoadState::Missing));
    };
    let stores = &app.stores;
    stores.set_current_project(project);
    app.ask(WaitForCommandTerminalRestore { project_id })
        .await?;
    if life.is_over() {
        return Ok(None);
    }
    let ((), synced, ()) = try_join3(
        stores.load_config(),
        stores.sync_sessions(),
        stores.load_agent_list(),
    )
    .await?;
    let loaded = synced || stores.sync_sessions().await?;
    Ok(Some(if loaded {
        LoadState::Ready
    } else {
        LoadState::Failed
    }))
}

fn use_seed_command_terminal_window(project_id: &str) -> LoadState {
    let app = use_pop_out_app();
    let mut load_state = use_signal(|| LoadState::Loading);
    use_effect_on(project_id.to_owned(), move |project_id| {
        let life = Life::default();
        let (window, lives, project_id) = (app.clone(), life.clone(), project_id.clone());
        drop(app.start(async move {
            let state = match seed(&window, project_id, &lives).await {
                Ok(state) => state,
                Err(error) => {
                    tracing::error!(error = error.message, "the terminals could not be loaded");
                    window.report("command_terminal_boot", &error);
                    Some(LoadState::Failed)
                }
            };
            if let Some(state) = state.filter(|_| !lives.is_over()) {
                load_state.set(state);
            }
        }));
        life.end_on_drop()
    });
    load_state()
}

fn use_publish_command_terminal_focus(project_id: &str) {
    let app = use_pop_out_app();
    let windows = app.windows.clone();
    let shown = use_picked(project_id.to_owned(), move |project_id| {
        let state = SESSIONS.read();
        let slots = windows.command_terminal_slots();
        let of_slot = |slot: &String| {
            let entry = state
                .transient_sessions
                .get(&transient_key(project_id, slot))?;
            Some(entry.session_id.clone()).filter(|id| !id.is_empty())
        };
        let terminals: Vec<String> = slots.iter().filter_map(of_slot).collect();
        (terminals, mounted_shell_pane_ids(&state))
    });
    use_effect_on(shown, move |(terminals, shells)| {
        publish_focused_terminals(&app, terminals.iter().chain(shells).cloned().collect());
    });
}

#[component]
pub fn PopOutCommandTerminalRoot(params: PopOutProjectParams) -> Element {
    let app = use_pop_out_app();
    let project_id = params.project_id;
    let load_state = use_seed_command_terminal_window(&project_id);
    app.windows.use_close_command_window_on_removal();
    use_publish_command_terminal_focus(&project_id);
    let hide = {
        let app = app.clone();
        use_callback(move |()| app.close_this_window())
    };
    let screens = &app.screens;
    let content = match load_state {
        LoadState::Missing => rsx! {
            div {
                class: "flex-1 flex items-center justify-center text-sm text-fg-muted",
                "data-testid": "command-terminal-window-missing",
                {t!("This project is no longer in Kangentic.")}
            }
        },
        LoadState::Failed => rsx! {
            div {
                class: "flex-1 flex items-center justify-center text-sm text-fg-muted",
                "data-testid": "command-terminal-window-failed",
                {t!("Couldn't load the terminals for this window.")}
            }
        },
        LoadState::Loading => {
            screens.centered_spinner(Some("flex-1"), Some("command-terminal-window-loading"))
        }
        LoadState::Ready => rsx! {
            {screens.command_terminal_layer(hide)}
            {screens.command_terminal_browser_host(project_id.clone())}
        },
    };
    rsx! {
        {screens.command_terminal_browser_bridge(project_id.clone())}
        {content}
    }
}
