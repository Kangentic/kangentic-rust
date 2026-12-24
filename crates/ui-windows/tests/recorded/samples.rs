//! Made-up data, filled in where a test says nothing.

use kangentic_shared_types::{Project, Session, Swimlane, Task};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// A task with these fields. The rest is empty.
pub fn task(fields: &Value) -> Task {
    let mut whole: Value = serde_json::from_str(
        r#"{
        "id": "t1", "display_id": 1, "title": "", "description": "", "issue_links": [], "artifacts": [],
        "swimlane_id": "todo", "position": 0, "labels": [], "priority": 0, "run_mode": "column",
        "automations_disabled": false, "skipped_swimlane_ids": [], "wait_swimlane_ids": [],
        "attachment_count": 0, "created_at": "", "updated_at": "", "agent": null, "session_id": null,
        "worktree_path": null, "worktree_folder": null, "worktree_skip_reason": null, "branch_name": null,
        "pr_number": null, "pr_url": null, "pr_state": null, "pr_merge_readiness": null, "pr_head_sha": null,
        "pr_head_branch": null, "pr_head_repository": null, "pr_maintainer_can_push": null,
        "pr_head_local_sha": null, "head_sha": null, "pushed_branch": null, "external_id": null,
        "external_source": null, "external_url": null, "base_branch": null, "resolved_base_branch": null,
        "use_worktree": null, "model_override": null, "effort_override": null, "agent_override": null,
        "permission_mode": null, "auto_command": null, "profile_id": null, "workflow_id": null,
        "workflow_project_id": null, "route_start_swimlane_id": null, "route_last_swimlane_id": null,
        "canvas_x": null, "canvas_y": null, "plan_approval": null, "auto_command_state": null,
        "auto_command_text": null, "auto_command_error": null, "auto_command_at": null,
        "detail_view_state": null, "archived_at": null
    }"#,
    )
    .expect("the usual task");
    if let (Some(whole), Some(fields)) = (whole.as_object_mut(), fields.as_object()) {
        whole.extend(fields.clone());
    }
    serde_json::from_value(whole).expect("a task")
}

/// The whole with these fields, and `null` for each of the `nulls` they do not name.
fn filled<T: DeserializeOwned>(mut whole: Value, nulls: &[&str], fields: &Value) -> T {
    for name in nulls {
        whole[*name] = Value::Null;
    }
    for (name, value) in fields.as_object().expect("fields") {
        whole[name] = value.clone();
    }
    serde_json::from_value(whole).expect("a whole record")
}

pub fn session(fields: &Value) -> Session {
    let whole = json!({
        "id": "s1", "taskId": "t1", "projectId": "p", "pid": null, "status": "running", "shell": "sh",
        "cwd": "/", "startedAt": "", "exitCode": null, "resuming": false,
    });
    filled(whole, &["agentSessionId"], fields)
}

pub fn swimlane(fields: &Value) -> Swimlane {
    let whole = json!({
        "id": "a", "name": "", "position": 0, "color": "", "is_archived": false, "is_ghost": false,
        "auto_spawn": false, "auto_command_mode": "", "first_message_enabled": false, "plan_approval": "",
        "handoff_context": false, "session_target": "", "session_spawn_strategy": "", "created_at": "",
    });
    let nulls = [
        "description",
        "role",
        "icon",
        "permission_mode",
        "auto_command",
        "first_message",
        "first_message_filter",
        "first_message_condition",
        "plan_exit_target_id",
        "agent_override",
        "model_override",
        "effort_override",
        "max_agents",
    ];
    filled(whole, &nulls, fields)
}

pub fn project(id: &str) -> Project {
    let whole = json!({
        "id": id, "name": "", "path": "", "default_agent": "", "position": 0, "last_opened": "",
        "created_at": "",
    });
    let nulls = ["github_url", "default_model", "default_effort", "group_id"];
    filled(whole, &nulls, &json!({}))
}
