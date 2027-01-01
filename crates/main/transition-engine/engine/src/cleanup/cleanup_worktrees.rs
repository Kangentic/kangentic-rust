//! The app's own worktrees, as the cleanup of a project asks for them.

use std::sync::Arc;
use std::time::Duration;

use futures_util::future::{BoxFuture, LocalBoxFuture};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_git_worktrees::Worktrees;
use kangentic_git_worktrees::create::spare_worktree::is_spare_worktree_folder;
use kangentic_git_worktrees::create::worktree_task_mark::read_task_mark;
use kangentic_git_worktrees::disk::WorktreeDisk;
use kangentic_git_worktrees::error::caught;
use kangentic_git_worktrees::git::git_queue::{GitLockOptions, GitQueueClearedError};
use kangentic_git_worktrees::git::remote_worktree::worktree_owner_of;
use kangentic_git_worktrees::removal::project_ownership::VerifiedOwnership;
use kangentic_git_worktrees::removal::project_ownership::set_aside::SetAsideKind;
use kangentic_git_worktrees::removal::rm_with_retry::RemoveWithRetryOptions;
use kangentic_git_worktrees::removal::worktree_removal::{
    WorktreeRemovalCaller, WorktreeRemovalOptions, WorktreeRemovalProfile,
};
use kangentic_git_worktrees::worktree_manager::WorktreeManager;
use kangentic_shared_types::Task;

use crate::cleanup::cleanup_outside::{CleanupWorktrees, DoneRemovals};

/// The app's [`CleanupWorktrees`].
#[derive(Clone)]
pub struct ProjectWorktrees {
    pub worktrees: Worktrees,
    /// The one the worktrees were made with.
    pub disk: Arc<dyn WorktreeDisk>,
}

impl CleanupWorktrees for ProjectWorktrees {
    type Ownership = VerifiedOwnership;
    type Removals = ManagedRemovals;

    fn read_task_mark<'a>(
        &'a self,
        folder: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<String>, Caught>> {
        let platform = self.worktrees.git().parts().platform;
        let (disk, folder) = (Arc::clone(&self.disk), folder.to_owned());
        Box::pin(async move {
            let read =
                tokio::task::spawn_blocking(move || read_task_mark(&*disk, platform, &folder));
            match read.await {
                Ok(mark) => mark.map_err(|error| caught(&error)),
                Err(error) => Err(caught(&error)),
            }
        })
    }

    fn is_marked_for_another_task<'a>(
        &'a self,
        folder: &'a str,
        task_id: &'a str,
    ) -> LocalBoxFuture<'a, bool> {
        Box::pin(self.worktrees.is_marked_for_another_task(folder, task_id))
    }

    fn is_creation_in_flight(&self, folder: &str) -> bool {
        self.worktrees.is_worktree_creation_in_flight(folder)
    }

    fn is_spare(&self, folder_name: &str) -> bool {
        is_spare_worktree_folder(folder_name)
    }

    fn clear_links<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, bool> {
        Box::pin(async move {
            let options = RemoveWithRetryOptions::default();
            self.worktrees.clear_worktree_links(folder, &options).await
        })
    }

    fn remove_with_retry<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, Result<(), Caught>> {
        Box::pin(async move {
            let options = RemoveWithRetryOptions::default();
            let removed = self.worktrees.remove_with_retry(folder, &options).await;
            removed.map_err(|error| caught(&error))
        })
    }

    fn move_into_set_aside<'a>(
        &'a self,
        project_path: &'a str,
        kind: SetAsideKind,
        folder: &'a str,
    ) -> LocalBoxFuture<'a, ()> {
        Box::pin(async move {
            self.worktrees
                .move_into_set_aside(project_path, kind, folder)
                .await;
        })
    }

    fn purge_expired_set_aside<'a>(
        &'a self,
        ownership: &'a VerifiedOwnership,
        now_ms: i64,
    ) -> LocalBoxFuture<'a, ()> {
        Box::pin(async move {
            self.worktrees
                .purge_expired_set_aside(ownership, now_ms)
                .await;
        })
    }

    fn schedule_removed_worktree_deletion(&self, project_path: &str) {
        self.worktrees
            .schedule_removed_worktree_deletion(project_path);
    }

    fn removals<'a>(
        &'a self,
        project_path: &'a str,
    ) -> LocalBoxFuture<'a, Result<ManagedRemovals, Caught>> {
        Box::pin(async move {
            let manager = self.worktrees.manager(project_path).await;
            manager
                .map(|manager| ManagedRemovals(Arc::new(manager)))
                .map_err(|error| caught(&error))
        })
    }
}

/// The removals of one project, through its worktree manager.
pub struct ManagedRemovals(Arc<WorktreeManager>);

/// Why work in the queue has no answer: its own failure, or the project closed while it waited.
struct NotDone(Caught);

impl From<GitQueueClearedError> for NotDone {
    fn from(error: GitQueueClearedError) -> Self {
        Self(caught(&error))
    }
}

impl DoneRemovals for ManagedRemovals {
    fn in_turn(
        &self,
        label: String,
        work: BoxFuture<'static, Result<bool, Caught>>,
    ) -> LocalBoxFuture<'_, Result<bool, Caught>> {
        let options = GitLockOptions::background(label);
        let done = self
            .0
            .with_lock(options, move || async move { work.await.map_err(NotDone) });
        Box::pin(async move { done.await.map_err(|NotDone(error)| error) })
    }

    fn move_aside(
        &self,
        task: &Task,
        folder: &str,
        timeout: Duration,
    ) -> BoxFuture<'static, Result<bool, Caught>> {
        let options = WorktreeRemovalOptions {
            timeout: Some(timeout),
            ..WorktreeRemovalOptions::of(worktree_owner_of(task))
        };
        let (manager, folder) = (Arc::clone(&self.0), folder.to_owned());
        Box::pin(async move {
            let moved = manager.move_worktree_aside(&folder, &options).await;
            moved.map_err(|error| caught(&error))
        })
    }

    fn remove_in_place(
        &self,
        task: &Task,
        folder: &str,
        timeout: Duration,
        reap_left_running: bool,
    ) -> BoxFuture<'static, Result<bool, Caught>> {
        let options = WorktreeRemovalOptions {
            timeout: Some(timeout),
            profile: WorktreeRemovalProfile::Fast,
            caller: Some(WorktreeRemovalCaller::StartupRetry),
            reap_left_running,
            ..WorktreeRemovalOptions::of(worktree_owner_of(task))
        };
        let (manager, folder) = (Arc::clone(&self.0), folder.to_owned());
        Box::pin(async move {
            let removed = manager.remove_worktree(&folder, &options).await;
            removed.map_err(|error| caught(&error))
        })
    }
}
