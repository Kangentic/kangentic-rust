//! Made-up data, filled in where a test says nothing.

use kangentic_shared_types::Task;
use serde_json::Value;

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
