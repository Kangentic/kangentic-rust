//! Which project the settings panel shows.

use kangentic_shared_types::Project;
use kangentic_ui_stores::Shared;

/// The project the panel was opened for, or the open one. `None` when no project has that path.
#[must_use]
pub fn resolve_settings_project(
    project_settings_path: Option<&str>,
    current_project: Option<&Shared<Project>>,
    projects: &[Shared<Project>],
) -> Option<Shared<Project>> {
    let not_empty = |path: &&str| !path.is_empty();
    let target = project_settings_path
        .filter(not_empty)
        .or_else(|| current_project.map(|project| project.path.as_str()))
        .filter(not_empty)?;
    current_project
        .filter(|project| project.path == target)
        .or_else(|| projects.iter().find(|project| project.path == target))
        .cloned()
}
