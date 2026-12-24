//! `task-running-work.ts`: what a task would lose, before an agent resets it.

use futures_util::future::LocalBoxFuture;
use kangentic_git_core::Git;
use kangentic_git_core::worktree_head::WorktreeWork;
use kangentic_shared_types::Task;

/// `TaskWorktreeRead`
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskWorktreeRead {
    Readable {
        base_branch: String,
        work: WorktreeWork,
    },
    /// The folder is there, and git does not read it.
    Unreadable,
}

/// `TaskRunningWork`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskRunningWork {
    pub live_agent: bool,
    /// `None` for a task with no worktree, and no branch of one.
    pub worktree: Option<TaskWorktreeRead>,
}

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
    let base_branch = named(&task.resolved_base_branch).unwrap_or_else(|| default_base_branch_of(task));
    if !worktrees.exists(&worktree_path) {
        return named(&task.branch_name).map(|branch| TaskWorktreeRead::Readable {
            base_branch,
            work: WorktreeWork {
                branch: Some(branch),
                commits_not_on_base: None,
                uncommitted_files: 0,
            },
        });
    }
    let work = worktrees.work(&worktree_path, &base_branch).await;
    Some(match work {
        Some(work) => TaskWorktreeRead::Readable { base_branch, work },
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
