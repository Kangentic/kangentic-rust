use dioxus::prelude::*;
use futures_util::future::try_join;
use kangentic_i18n::t;
use kangentic_shared_domain::pop_out::shell_pane_owner_from_pop_out_params;
use kangentic_shared_types::PopOutTaskParams;

use super::publish_focused_terminals;
use crate::app::use_pop_out_app;
use kangentic_ui_stores_board::screen::{Life, SESSIONS, use_effect_on, use_shown};
use kangentic_ui_stores_board::sessions::select_shell_pane_session;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoadState {
    Loading,
    Ready,
    Failed,
}

#[component]
pub fn PopOutShellRoot(params: PopOutTaskParams) -> Element {
    let app = use_pop_out_app();
    let mut load_state = use_signal(|| LoadState::Loading);
    let session_id = use_shown(&SESSIONS, params, |state, params| {
        let owner = shell_pane_owner_from_pop_out_params(params);
        let session =
            select_shell_pane_session(&state.sessions, Some(&params.project_id), Some(&owner))?;
        Some(session.id.clone())
    });
    use_effect_on((), {
        let app = app.clone();
        move |()| {
            let life = Life::default();
            let (window, lives) = (app.clone(), life.clone());
            drop(app.start(async move {
                let load = async {
                    let stores = &window.stores;
                    let ((), synced) =
                        try_join(stores.load_config(), stores.sync_sessions()).await?;
                    Ok(synced || stores.sync_sessions().await?)
                };
                let loaded = load.await.unwrap_or_else(|error| {
                    window.report("shell_boot", &error);
                    false
                });
                if !lives.is_over() {
                    load_state.set(if loaded {
                        LoadState::Ready
                    } else {
                        LoadState::Failed
                    });
                }
            }));
            life.end_on_drop()
        }
    });
    let session_id = session_id.filter(|id| !id.is_empty());
    use_effect_on(session_id.clone(), {
        let app = app.clone();
        move |session_id| publish_focused_terminals(&app, session_id.iter().cloned().collect())
    });
    match (load_state(), session_id) {
        (LoadState::Loading, _) => app
            .screens
            .centered_spinner(None, Some("popout-shell-loading")),
        (LoadState::Ready, Some(session_id)) => app.screens.shell_pane(session_id),
        (state, _) => rsx! {
            div {
                class: "flex items-center justify-center h-full text-sm text-fg-disabled",
                "data-testid": "popout-shell-ended",
                if state == LoadState::Failed {
                    {t!("The shell could not be read")}
                } else {
                    {t!("The shell has ended")}
                }
            }
        },
    }
}
