//! Where an agent draws an artifact before it saves one.

use kangentic_agent_common::Platform;
use kangentic_shared_domain::git::resolve_project_root;

pub const DRAWINGS_FOLDER: &str = "drawings";
/// What the folder of a page that is being published ends with.
pub const PUBLISH_FOLDER_SUFFIX: &str = "-publish";

/// The folder a task's agent runs in: its worktree, or the project.
#[must_use]
pub fn agent_run_folder_for<'a>(worktree_path: Option<&'a str>, project_path: &'a str) -> &'a str {
    worktree_path.unwrap_or_else(|| resolve_project_root(project_path))
}

/// A task's folder for drawings, on the computer this runs on.
#[must_use]
pub fn drawing_folder_for(
    platform: Platform,
    task_id: &str,
    worktree_path: Option<&str>,
    project_path: &str,
) -> String {
    let folder = agent_run_folder_for(worktree_path, project_path);
    platform.join(&[folder, ".kangentic", DRAWINGS_FOLDER, task_id])
}
