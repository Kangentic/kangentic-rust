use kangentic_shared_types::Project;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores::Shared;

use super::settings_target_project::resolve_settings_project;
use crate::app::use_stats_accounts_app;

/// The project whose settings show, kept up to date.
#[must_use]
pub fn use_settings_project() -> Option<Shared<Project>> {
    let app = use_stats_accounts_app();
    let path = use_store(app.configs.store(), |state| {
        state.project_settings_path.clone()
    });
    use_store(app.projects.store(), move |state| {
        resolve_settings_project(
            path.as_deref(),
            state.current_project.as_ref(),
            &state.projects,
        )
    })
}
