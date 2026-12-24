//! Whole records from the few fields a recording gives.

use kangentic_shared_types::{BacklogTask, Session, Swimlane, Task};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// `nulls` are the fields that have to be there and may be null.
fn filled<Record: DeserializeOwned>(mut record: Value, nulls: &[&str], fields: &Value) -> Record {
    for name in nulls {
        record[name] = Value::Null;
    }
    for (name, value) in fields.as_object().unwrap() {
        record[name] = value.clone();
    }
    serde_json::from_value(record).unwrap()
}

pub fn task(fields: &Value) -> Task {
    let whole = json!({
        "id": "t1", "display_id": 1, "title": "", "description": "", "issue_links": [], "artifacts": [],
        "swimlane_id": "todo", "position": 0, "labels": [], "priority": 0, "run_mode": "agent",
        "automations_disabled": false, "skipped_swimlane_ids": [], "wait_swimlane_ids": [],
        "attachment_count": 0, "created_at": "", "updated_at": "",
    });
    let nulls = [
        "agent",
        "session_id",
        "worktree_path",
        "worktree_folder",
        "worktree_skip_reason",
        "branch_name",
        "pr_number",
        "pr_url",
        "pr_state",
        "pr_merge_readiness",
        "pr_head_sha",
        "pr_head_branch",
        "pr_head_repository",
        "pr_maintainer_can_push",
        "pr_head_local_sha",
        "head_sha",
        "pushed_branch",
        "external_id",
        "external_source",
        "external_url",
        "base_branch",
        "resolved_base_branch",
        "use_worktree",
        "model_override",
        "effort_override",
        "agent_override",
        "permission_mode",
        "auto_command",
        "profile_id",
        "workflow_id",
        "workflow_project_id",
        "route_start_swimlane_id",
        "route_last_swimlane_id",
        "canvas_x",
        "canvas_y",
        "plan_approval",
        "auto_command_state",
        "auto_command_text",
        "auto_command_error",
        "auto_command_at",
        "detail_view_state",
        "archived_at",
    ];
    filled(whole, &nulls, fields)
}

pub fn backlog_task(fields: &Value) -> BacklogTask {
    let whole = json!({
        "id": "b1", "title": "", "description": "", "priority": 0, "labels": [], "position": 0,
        "attachment_count": 0, "created_at": "", "updated_at": "",
    });
    let nulls = [
        "assignee",
        "due_date",
        "item_type",
        "external_id",
        "external_source",
        "external_url",
        "sync_status",
        "external_metadata",
    ];
    filled(whole, &nulls, fields)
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

/// A workflow that nothing reads, for a record that has to have one.
pub fn workflow() -> Value {
    json!({
        "id": "w", "title": "", "brief": null, "source_task_id": null, "state": "running", "draft": null,
        "color_slot": 0, "revision": 0, "created_at": "", "started_at": null, "finished_at": null,
        "paused_at": null, "reopened_tasks": null, "agent_name": null, "agent_session_id": null,
        "agent_cwd": null, "agent_cli_target": null, "agent_read_project_ids": [], "plan_approval": null,
    })
}
