//! `task-running-work.ts`: what a task would lose, before an agent resets it.

use futures_util::future::LocalBoxFuture;
use kangentic_agent_commands::app::{TaskRunningWork, TaskWorktreeRead};
use kangentic_git_core::Git;
use kangentic_git_core::worktree::worktree_head::WorktreeWork;
use kangentic_shared_types::Task;

/// The worktrees on the disk.
pub trait WorktreeLook {
    fn exists(&self, worktree_path: &str) -> bool;

    /// `readWorktreeWork`
    fn work<'a>(
        &'a self,
        worktree_path: &'a str,
        base_branch: &'a str,
    ) -> LocalBoxFuture<'a, Option<WorktreeWork>>;
}

impl WorktreeLook for Git {
    fn exists(&self, worktree_path: &str) -> bool {
        self.parts().files.exists(worktree_path)
    }

    fn work<'a>(
        &'a self,
        worktree_path: &'a str,
        base_branch: &'a str,
    ) -> LocalBoxFuture<'a, Option<WorktreeWork>> {
        Box::pin(self.read_worktree_work(worktree_path, base_branch))
    }
}

async fn read_task_worktree(
    worktrees: &dyn WorktreeLook,
    task: &Task,
    default_base_branch_of: impl FnOnce(&Task) -> String,
) -> Option<TaskWorktreeRead> {
    let named = |text: &Option<String>| text.clone().filter(|text| !text.is_empty());
    let worktree_path = named(&task.worktree_path)?;
    let base_branch =
        named(&task.resolved_base_branch).unwrap_or_else(|| default_base_branch_of(task));
    if !worktrees.exists(&worktree_path) {
        return named(&task.branch_name).map(|branch| TaskWorktreeRead::Read {
            branch: Some(branch),
            base_branch,
            commits_not_on_base: None,
            uncommitted_files: 0,
        });
    }
    let work = worktrees.work(&worktree_path, &base_branch).await;
    Some(match work {
        Some(work) => TaskWorktreeRead::Read {
            branch: work.branch,
            base_branch,
            commits_not_on_base: work.commits_not_on_base,
            uncommitted_files: u64::try_from(work.uncommitted_files).unwrap_or(u64::MAX),
        },
        None => TaskWorktreeRead::Unreadable,
    })
}

/// `readTaskRunningWork`. The agent is looked for last, so one that started meanwhile counts.
pub async fn read_task_running_work(
    worktrees: &dyn WorktreeLook,
    task: &Task,
    default_base_branch_of: impl FnOnce(&Task) -> String,
    has_live_or_starting_session: impl FnOnce(&str) -> bool,
) -> TaskRunningWork {
    let worktree = read_task_worktree(worktrees, task, default_base_branch_of).await;
    TaskRunningWork {
        live_agent: has_live_or_starting_session(&task.id),
        worktree,
    }
}
