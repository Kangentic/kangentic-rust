//! `pr-link-reset.ts`: a task that goes back to To Do forgets its pull request, because its next work is new.

use kangentic_db_repositories::{RepositoryError, TaskRepository};
use kangentic_shared_types::{Task, TaskUpdateInput, ipc::TASK_PR_LINK_CHANGED};

use crate::identity::holds_pr_identity;
use crate::linking::{PrLinks, filled, short};
use crate::task_patch::unchanged;

impl PrLinks {
    /// `forgetPRLinkOnTodoReset(context, tasks, snapshot, projectId)`: whether there was something to forget.
    /// `snapshot` is the task as it was before the move, and `tasks` its board now.
    ///
    /// # Errors
    /// When the task cannot be read or written.
    pub fn forget_pr_link_on_todo_reset(
        &self,
        tasks: &TaskRepository<'_>,
        snapshot: &Task,
        project_id: &str,
    ) -> Result<bool, RepositoryError> {
        let own_work = [
            &snapshot.worktree_path,
            &snapshot.branch_name,
            &snapshot.pushed_branch,
            &snapshot.head_sha,
        ];
        // A task that never worked keeps a link somebody gave it by hand.
        if own_work
            .into_iter()
            .all(|text| filled(text.as_deref()).is_none())
        {
            return Ok(false);
        }
        let Some(current) = tasks.get_by_id(&snapshot.id)?.filter(holds_pr_identity) else {
            return Ok(false);
        };
        tasks.update(TaskUpdateInput {
            pr_url: Some(None),
            pr_number: Some(None),
            pr_state: Some(None),
            pr_merge_readiness: Some(None),
            pr_head_sha: Some(None),
            pr_head_branch: Some(None),
            pr_head_repository: Some(None),
            pr_maintainer_can_push: Some(None),
            pr_head_local_sha: Some(None),
            pushed_branch: Some(None),
            head_sha: Some(None),
            ..unchanged(&snapshot.id)
        })?;
        self.cancel_verdict_repolls_for_task(&snapshot.id);
        if current.pr_url.is_some()
            || current.pr_number.is_some()
            || current.pr_state.is_some()
            || current.pr_merge_readiness.is_some()
        {
            let announcements = &self.parts().announcements;
            announcements.send_to_renderer(TASK_PR_LINK_CHANGED, &[project_id.into()]);
        }
        let forgotten = current.pr_number.map_or_else(
            || "its PR anchors".to_owned(),
            |number| format!("PR #{number}"),
        );
        tracing::info!(
            "[TASK_MOVE] Forgot {forgotten} for task {} (moved to To Do)",
            short(&snapshot.id)
        );
        Ok(true)
    }
}
