//! A change to a task's row that names only some of its fields.

use kangentic_shared_types::TaskUpdateInput;

/// The change that changes nothing, to fill in with `..`.
pub(crate) fn no_change(task_id: &str) -> TaskUpdateInput {
    TaskUpdateInput {
        id: task_id.to_owned(),
        agent_override: None,
        model_override: None,
        effort_override: None,
        permission_mode: None,
        title: None,
        description: None,
        swimlane_id: None,
        position: None,
        agent: None,
        session_id: None,
        worktree_path: None,
        branch_name: None,
        pr_number: None,
        pr_url: None,
        pr_state: None,
        pr_merge_readiness: None,
        pr_head_sha: None,
        pr_head_branch: None,
        pr_head_repository: None,
        pr_maintainer_can_push: None,
        pr_head_local_sha: None,
        head_sha: None,
        pushed_branch: None,
        base_branch: None,
        resolved_base_branch: None,
        use_worktree: None,
        labels: None,
        priority: None,
        profile_id: None,
        run_mode: None,
        automations_disabled: None,
        artifact_changes: None,
        issue_link_changes: None,
    }
}
