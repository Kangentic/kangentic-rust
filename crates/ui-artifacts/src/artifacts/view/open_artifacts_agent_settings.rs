//! The way from the Artifacts view to Settings > Artifacts, where the Design agent is chosen.
//!
//! A window of its own has no settings, so it asks the core, and the main window opens them.

use kangentic_core_link::Update;
use kangentic_ui_stores_board::pop_out::read_descriptor::is_pop_out_window;
use kangentic_ui_stores_board::screen::use_effect_on;

use crate::app::{ArtifactsApp, use_artifacts_app};
use crate::messages::{OpenSettings, SettingsRequested};

/// Opens Settings > Artifacts in this window, which has to be the main one.
pub fn open_artifacts_settings(app: &ArtifactsApp) {
    app.configs.set(|state| state.set_last_settings_tab("artifacts"));
    app.configs.set_settings_open(true);
}

pub fn open_artifacts_agent_settings(app: &ArtifactsApp) {
    if is_pop_out_window(&*app.pop_out) {
        drop(app.ask(OpenSettings {}));
    } else {
        open_artifacts_settings(app);
    }
}

/// The main window's part: opens the tab when a window of its own asks for it.
pub fn use_artifacts_settings_requests() {
    let app = use_artifacts_app();
    use_effect_on((), move |()| {
        let core = app.core.clone();
        core.follow::<SettingsRequested>(move |update| {
            if let Update::Change { .. } = update {
                open_artifacts_settings(&app);
            }
        })
    });
}
