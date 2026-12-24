//! Tasks, columns and projects of which a recording names only the members that matter.

use kangentic_shared_types::{Project, Swimlane, Task};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

fn filled<Row: DeserializeOwned>(mut row: Value, given: &Value) -> Row {
    let members = given.as_object().unwrap().clone();
    row.as_object_mut().unwrap().extend(members);
    serde_json::from_value(row).unwrap()
}

pub fn task(given: &Value) -> Task {
    let row = json!({
        "id": "t0", "display_id": 1, "title": "", "description": "", "issue_links": [], "artifacts": [],
        "swimlane_id": "c1", "position": 0, "agent": null, "session_id": null, "worktree_path": null,
        "worktree_folder": null, "worktree_skip_reason": null, "branch_name": null, "pr_number": null,
        "pr_url": null, "pr_state": null, "pr_merge_readiness": null, "pr_head_sha": null,
        "pr_head_branch": null, "pr_head_repository": null, "pr_maintainer_can_push": null,
        "pr_head_local_sha": null, "head_sha": null, "pushed_branch": null, "external_id": null,
        "external_source": null, "external_url": null, "base_branch": null, "resolved_base_branch": null,
        "use_worktree": null, "labels": [], "priority": 0, "model_override": null, "effort_override": null,
        "agent_override": null, "permission_mode": null, "auto_command": null, "profile_id": null,
        "run_mode": "column_settings", "automations_disabled": false, "workflow_id": null,
        "workflow_project_id": null, "route_start_swimlane_id": null, "route_last_swimlane_id": null,
        "skipped_swimlane_ids": [], "wait_swimlane_ids": [], "canvas_x": null, "canvas_y": null,
        "plan_approval": null, "attachment_count": 0, "auto_command_state": null, "auto_command_text": null,
        "auto_command_error": null, "auto_command_at": null, "detail_view_state": null, "archived_at": null,
        "created_at": "2026-01-01T00:00:00.000Z", "updated_at": "2026-01-01T00:00:00.000Z",
    });
    filled(row, given)
}

pub fn column(given: &Value) -> Swimlane {
    let row = json!({
        "id": "c0", "name": "", "description": null, "role": null, "position": 0, "color": "#000000",
        "icon": null, "is_archived": false, "is_ghost": false, "permission_mode": null, "auto_spawn": true,
        "auto_command": null, "auto_command_mode": "immediate", "first_message_enabled": true,
        "first_message": null, "first_message_filter": null, "first_message_condition": null,
        "plan_exit_target_id": null, "plan_approval": "manual", "agent_override": null,
        "model_override": null, "effort_override": null, "handoff_context": false, "session_target": "main",
        "session_spawn_strategy": "create_or_resume", "max_agents": null,
        "created_at": "2026-01-01T00:00:00.000Z",
    });
    filled(row, given)
}

pub fn project(id: &str, given: &Value) -> Project {
    let row = json!({
        "id": id, "name": format!("Project {id}"), "path": format!("/work/{id}"), "github_url": null,
        "default_agent": "claude", "default_model": null, "default_effort": null, "group_id": null,
        "position": 0, "last_opened": "2026-01-01T00:00:00.000Z", "created_at": "2026-01-01T00:00:00.000Z",
    });
    filled(row, given)
}
