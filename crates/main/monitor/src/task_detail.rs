//! What a task's details need when its project is not the open one: `task-detail-bundle.ts`.

use kangentic_shared_types::{
    AppConfig, TaskDetailBundle, TaskDetailBundleConfig, TaskDetailBundleShortcut,
};
use serde_json::{Map, Value};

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
        boards: projects.boards(project_id)?,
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

/// The shortcuts of a project's files. What somebody broke of one there is empty, as in the settings, and one of no known place
/// is left out.
#[must_use]
pub fn shortcuts_of(entries: &[Map<String, Value>]) -> Vec<TaskDetailBundleShortcut> {
    let shown = entries.iter().filter_map(|entry| {
        let text = |name| entry.get(name).and_then(Value::as_str).map(str::to_owned);
        Some(TaskDetailBundleShortcut {
            id: text("id"),
            label: text("label").unwrap_or_default(),
            icon: text("icon"),
            command: text("command").unwrap_or_default(),
            source: serde_json::from_value(entry.get("source")?.clone()).ok()?,
        })
    });
    shown.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_broken_shortcut_is_shown_with_what_is_left_of_it() {
        let entries = [
            json!({ "id": "a", "label": "Open", "icon": "code", "command": "code .", "source": "team" }),
            json!({ "id": 5, "label": ["x"], "command": null, "source": "local" }),
            json!({ "id": "b", "label": "Nowhere", "command": "x", "source": "elsewhere" }),
            json!({ "id": "c", "label": "Without a place", "command": "x" }),
        ];
        let entries = entries.map(|entry| entry.as_object().unwrap().clone());
        let shown = serde_json::to_value(shortcuts_of(&entries)).unwrap();
        let shown = shown.as_array().unwrap();
        assert_eq!(shown.len(), 2);
        assert_eq!(shown[0], json!(entries[0]));
        let left = [
            &shown[1]["label"],
            &shown[1]["command"],
            &shown[1]["source"],
        ];
        assert_eq!(left, ["", "", "local"]);
        assert!(shown[1]["id"].is_null());
    }
}
