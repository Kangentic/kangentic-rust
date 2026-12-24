//! `default-base-branch.ts`: the branch a project's tasks start from.

use std::path::Path;

use kangentic_app_config::config::{BoardConfigManager, ConfigManager, app_config};

/// `resolveProjectDefaultBaseBranch`
#[must_use]
pub fn resolve_project_default_base_branch(
    board: &BoardConfigManager,
    settings: &ConfigManager,
    project_path: &str,
) -> String {
    let project = Path::new(project_path);
    first_named(board.default_base_branch_for_path(project), || {
        let settings = settings.effective_config(Some(project));
        app_config(&settings).git.default_base_branch
    })
}

/// The board file's branch, the one of the settings, then `main`. An empty name is none.
pub(crate) fn first_named(board: Option<String>, settings: impl FnOnce() -> String) -> String {
    let named = |branch: &String| !branch.is_empty();
    board
        .filter(named)
        .or_else(|| Some(settings()).filter(named))
        .unwrap_or_else(|| "main".to_owned())
}
