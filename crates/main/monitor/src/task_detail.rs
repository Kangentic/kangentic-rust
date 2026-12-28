//! What a task's details need when its project is not the open one: `task-detail-bundle.ts`.

use kangentic_shared_types::{
    AppConfig, TaskDetailBundle, TaskDetailBundleConfig, TaskDetailBundleShortcut,
};

use super::MonitorProjects;
use crate::error::BoardError;

/// The settings of a project, by its folder.
pub trait ProjectSettings: Send + Sync {
    /// `getEffectiveConfig`: the app's settings with the project's own over them.
    fn effective_config(&self, project_path: &str) -> AppConfig;

    /// `getShortcutsForPath`
    fn shortcuts(&self, project_path: &str) -> Vec<TaskDetailBundleShortcut>;

    /// `getDefaultBaseBranchForPath`: the branch the team shares, if any.
    fn default_base_branch(&self, project_path: &str) -> Option<String>;
}

/// `buildTaskDetailBundle`. `None` when there is no such project or task.
///
/// # Errors
///
/// When the project's database cannot be read.
pub fn build_task_detail_bundle(
    projects: &dyn MonitorProjects,
    settings: &dyn ProjectSettings,
    project_id: &str,
    task_id: &str,
) -> Result<Option<TaskDetailBundle>, BoardError> {
    let Some(project) = projects.project(project_id)? else {
        return Ok(None);
    };
    let Some(task) = projects.task(project_id, task_id)? else {
        return Ok(None);
    };
    let config = settings.effective_config(&project.path);
    let team_branch = settings.default_base_branch(&project.path);
    Ok(Some(TaskDetailBundle {
        task,
        project_id: project_id.to_owned(),
        project_name: project.name,
        default_agent: Some(project.default_agent),
        swimlanes: projects.columns(project_id)?,
        shortcuts: settings.shortcuts(&project.path),
        config: TaskDetailBundleConfig {
            label_colors: config.backlog.label_colors,
            default_base_branch: team_branch
                .filter(|branch| !branch.is_empty())
                .unwrap_or(config.git.default_base_branch),
            worktrees_enabled: config.git.worktrees_enabled,
            agent_execution: config.agent.execution,
            browser_enabled: config.browser.and_then(|browser| browser.enabled) != Some(false),
        },
        project_path: project.path,
    }))
}
