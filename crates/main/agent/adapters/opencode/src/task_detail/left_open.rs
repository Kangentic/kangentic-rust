//! `left-open-task-windows.ts`: task windows a project in the background still has open.

use kangentic_shared_types::WORKSPACE_SCHEMA_VERSION;
use serde_json::{Map, Value};

/// Whether the saved layout of a project that is not in front has a window of the task.
///
/// `workspace_by_project` is the setting as it was read, because a window the disk damaged is skipped and
/// does not hide the others. The project in front is never answered from its layout, which lags behind a close.
#[must_use]
pub fn is_task_left_open_in_background(
    workspace_by_project: Option<&Map<String, Value>>,
    front_project_id: Option<&str>,
    project_id: &str,
    task_id: &str,
) -> bool {
    if front_project_id == Some(project_id) {
        return false;
    }
    let Some(workspace) = workspace_by_project.and_then(|layouts| layouts.get(project_id)) else {
        return false;
    };
    if workspace.get("version").and_then(Value::as_f64) != Some(WORKSPACE_SCHEMA_VERSION.get()) {
        return false;
    }
    let windows = workspace.get("windows").and_then(Value::as_array);
    windows.into_iter().flatten().any(|window| {
        let is_other_kind = matches!(
            window.get("kind").and_then(Value::as_str),
            Some("conversation" | "command-terminal")
        );
        window.get("taskId").and_then(Value::as_str) == Some(task_id) && !is_other_kind
    })
}
