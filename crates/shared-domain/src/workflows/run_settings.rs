//! How a planned task will run.

use kangentic_shared_types::{
    DEFAULT_PERMISSIONS, Number, PermissionMode, StringEnum, TaskRunMode, WorkflowTaskRunSettings,
};
use serde_json::{Map, Value};

use crate::js;

/// The settings of a task nobody changed anything of.
#[must_use]
pub fn default_run_settings() -> WorkflowTaskRunSettings {
    WorkflowTaskRunSettings {
        base_branch: None,
        use_worktree: None,
        run_mode: TaskRunMode::ColumnSettings.into(),
        profile_id: None,
        agent_override: None,
        model_override: None,
        effort_override: None,
        permission_mode: None,
    }
}

/// The permission modes in the order a refusal lists them.
#[must_use]
pub fn permission_modes() -> [PermissionMode; 6] {
    DEFAULT_PERMISSIONS.map(|(mode, _)| mode)
}

/// The settings in a stored entry. A value that is not valid counts as not set.
#[must_use]
pub fn read_run_settings(entry: &Map<String, Value>) -> WorkflowTaskRunSettings {
    let text = |key: &str| entry.get(key).and_then(Value::as_str);
    let filled = |key: &str| {
        text(key)
            .filter(|text| !js::trim(text).is_empty())
            .map(str::to_owned)
    };
    let use_worktree = entry
        .get("use_worktree")
        .and_then(Value::as_f64)
        .filter(|choice| *choice == 1.0 || *choice == 0.0);
    WorkflowTaskRunSettings {
        base_branch: filled("base_branch"),
        // Adding 0 makes -0 the same as 0.
        use_worktree: use_worktree.map(|choice| Number::new(choice + 0.0)),
        run_mode: text("run_mode")
            .and_then(TaskRunMode::from_text)
            .unwrap_or(TaskRunMode::ColumnSettings)
            .into(),
        profile_id: filled("profile_id"),
        agent_override: filled("agent_override"),
        model_override: filled("model_override"),
        effort_override: filled("effort_override"),
        permission_mode: text("permission_mode")
            .and_then(PermissionMode::from_text)
            .map(Into::into),
    }
}

/// Whether anything was set.
#[must_use]
pub fn has_run_settings(settings: &WorkflowTaskRunSettings) -> bool {
    *settings != default_run_settings()
}
