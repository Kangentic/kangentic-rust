//! The worktrees of the app, as a start asks for them.

use futures_util::future::LocalBoxFuture;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_git_worktrees::Worktrees;
use kangentic_git_worktrees::git::remote_worktree::{RemoteWorktreeOwnership, worktree_owner_of};
use kangentic_shared_types::Task;

use super::missing_worktree::StartupWorktrees;
use kangentic_accounts::report::caught_of;

impl StartupWorktrees for Worktrees {
    fn is_taken<'a>(
        &'a self,
        cwd: &'a str,
        task: &'a Task,
    ) -> LocalBoxFuture<'a, Result<bool, Caught>> {
        Box::pin(async move {
            let Some(backend) = self.remote_worktree_backend_for_worktree(cwd) else {
                return Ok(false);
            };
            let owner = worktree_owner_of(task);
            let ownership = backend.worktree_ownership(cwd, &owner).await;
            let ownership = ownership.map_err(|error| caught_of(error.inner()))?;
            Ok(ownership == RemoteWorktreeOwnership::NotOurs)
        })
    }

    fn may_have_worktree<'a>(
        &'a self,
        task: &'a Task,
        project_path: &'a str,
        worktrees_enabled: bool,
    ) -> LocalBoxFuture<'a, bool> {
        Box::pin(async move {
            let skip = self.worktree_skip_before_base(task, project_path, worktrees_enabled);
            skip.await.is_none()
        })
    }

    fn local_branch_sha<'a>(
        &'a self,
        project_path: &'a str,
        branch_name: &'a str,
    ) -> LocalBoxFuture<'a, Option<String>> {
        Box::pin(self.git().read_local_branch_sha(project_path, branch_name))
    }
}
