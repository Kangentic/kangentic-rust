//! What the edit form holds, against the task as it is saved.

use kangentic_shared_content::artifacts::task_artifacts::has_artifact_changes;
use kangentic_shared_content::board::task_description_limit::task_description_overage;
use kangentic_shared_types::{Number, Task, TaskUpdateInput};
use kangentic_ui_backlog::issue_links::issue_link_draft::has_issue_link_changes;
use kangentic_ui_hooks::use_branch_settings::BranchSettingsState;
use kangentic_ui_task_detail::use_task_actions::TaskForm;

/// Whether Cancel would lose something.
pub(super) fn is_edit_dirty(form: &TaskForm, branch: &BranchSettingsState, task: &Task) -> bool {
    let saved = TaskForm {
        // These two are changes already. The next lines ask whether there are any.
        artifact_changes: form.artifact_changes.clone(),
        issue_link_changes: form.issue_link_changes.clone(),
        ..TaskForm::of(task)
    };
    *form != saved
        || has_artifact_changes(Some(&form.artifact_changes))
        || has_issue_link_changes(&form.issue_link_changes)
        || branch.base_branch != task.base_branch.as_deref().unwrap_or_default()
        || branch.custom_branch_name != task.branch_name.as_deref().unwrap_or_default()
        || branch.use_worktree != task.use_worktree.map(|flag| flag != Number::ZERO)
}

/// Why the form cannot be saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SaveBlocks {
    pub(super) has_branch_name_error: bool,
    /// The characters the description is over the limit. A task saved over it may stay as long as it is.
    pub(super) description_overage: usize,
}

impl SaveBlocks {
    pub(super) fn of(form: &TaskForm, branch: &BranchSettingsState, task: &Task) -> Self {
        Self {
            has_branch_name_error: branch.branch_name_error.is_some(),
            description_overage: description_overage(form, task),
        }
    }

    pub(super) const fn can_save(self) -> bool {
        !self.has_branch_name_error && self.description_overage == 0
    }
}

fn description_overage(form: &TaskForm, task: &Task) -> usize {
    task_description_overage(&form.description, Some(&task.description))
}

/// What is saved when an agent starts while the form is up: these fields only, as in the original. `None` for a
/// description over the limit, which stays in the form, where its note says why.
pub(super) fn auto_save(form: &TaskForm, task: &Task) -> Option<TaskUpdateInput> {
    if description_overage(form, task) > 0 {
        return None;
    }
    Some(TaskUpdateInput {
        id: task.id.clone(),
        title: Some(form.title.clone()),
        description: Some(form.description.clone()),
        labels: Some(form.labels.clone()),
        priority: Some(form.priority),
        agent_override: None,
        model_override: None,
        effort_override: None,
        permission_mode: None,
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
        profile_id: None,
        run_mode: None,
        automations_disabled: None,
        artifact_changes: None,
        issue_link_changes: None,
    })
}
