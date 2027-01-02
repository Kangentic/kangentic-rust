//! `project-folder-removal.ts`: deletes the `.kangentic` folder of a project that was removed.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared, WeakShared, join_all};
use kangentic_activity_tracking::Timers;
use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::paths::is_same_path;
use kangentic_analytics::analytics::handled_report::ran_for_bucket;
use kangentic_git_core::process::zombie_reaper::ZombieReaper;
use kangentic_git_worktrees::Worktrees;
use kangentic_git_worktrees::error::WorktreeError;
use kangentic_git_worktrees::removal::removal_block::{RemovalBlock, blocked_path_inside};
use kangentic_git_worktrees::removal::rm_with_retry::RemoveWithRetryOptions;
use kangentic_git_worktrees::removal::worktree_removal::holder_tree_of;
use kangentic_shared_types::{ProjectDeleteResult, ProjectFolderLeft};
use kangentic_workflows::WorkflowError;
use tokio_util::sync::CancellationToken;

use crate::app::{AppState, Failure, FixedTags, HANDLER_STEP};

/// What a removal does with the folders of a project. The real one is [`WorktreeFolders`].
pub trait ProjectFolders {
    /// `deleteRemovedWorktreesNow`: whether a link stayed in one of the worktrees set aside before.
    fn delete_removed_worktrees<'a>(&'a self, project_path: &'a str) -> LocalBoxFuture<'a, bool>;

    /// `clearWorktreeLinks`: whether no link is left in the worktree.
    fn clear_links<'a>(
        &'a self,
        worktree_path: &'a str,
        tries: &'a RemoveWithRetryOptions,
    ) -> LocalBoxFuture<'a, bool>;

    fn exists(&self, path: &str) -> bool;

    /// `removeFolderWithinBudget`. It ends well when it is called off.
    fn remove<'a>(
        &'a self,
        folder: &'a str,
        signal: Option<&'a CancellationToken>,
    ) -> LocalBoxFuture<'a, Result<(), Failure>>;

    /// `holderTreeOf(await describeWorktreeHolders(folder))`
    fn holder_tree<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, &'static str>;

    /// `removalBlockOf(error)`: what kept the entry on the disk that `remove` failed with.
    fn blocked_by<'a>(&'a self, error: &'a Failure) -> LocalBoxFuture<'a, RemovalBlock>;
}

/// The folders on this computer.
pub struct WorktreeFolders {
    pub worktrees: Worktrees,
    pub reaper: Arc<ZombieReaper>,
}

impl ProjectFolders for WorktreeFolders {
    fn delete_removed_worktrees<'a>(&'a self, project_path: &'a str) -> LocalBoxFuture<'a, bool> {
        Box::pin(self.worktrees.delete_removed_worktrees_now(project_path))
    }

    fn clear_links<'a>(
        &'a self,
        worktree_path: &'a str,
        tries: &'a RemoveWithRetryOptions,
    ) -> LocalBoxFuture<'a, bool> {
        Box::pin(async move {
            self.worktrees
                .clear_worktree_links(worktree_path, tries)
                .await
        })
    }

    fn exists(&self, path: &str) -> bool {
        self.worktrees.git().parts().files.exists(path)
    }

    fn remove<'a>(
        &'a self,
        folder: &'a str,
        signal: Option<&'a CancellationToken>,
    ) -> LocalBoxFuture<'a, Result<(), Failure>> {
        Box::pin(async move {
            Ok(self
                .worktrees
                .remove_folder_within_budget(folder, signal)
                .await?)
        })
    }

    fn holder_tree<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, &'static str> {
        Box::pin(async move {
            holder_tree_of(&self.reaper.describe_worktree_holders(folder, None).await)
        })
    }

    fn blocked_by<'a>(&'a self, error: &'a Failure) -> LocalBoxFuture<'a, RemovalBlock> {
        Box::pin(async move {
            match error.downcast_ref::<WorktreeError>() {
                Some(error) => self.worktrees.removal_block_of(error).await,
                None => RemovalBlock::Other,
            }
        })
    }
}

impl fmt::Debug for WorktreeFolders {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WorktreeFolders")
            .finish_non_exhaustive()
    }
}

/// A report whose sender wants to know what became of it.
pub trait SentReports {
    /// `createChokepointReporter(source).report(error, ...)`, and then `wasSentToErrorReporting(error)`.
    fn report_and_tell(
        &self,
        source: &'static str,
        error: &Failure,
        tags: FixedTags<'_>,
        detail_tags: FixedTags<'_>,
    ) -> bool;
}

/// `ProjectFolderRemoval`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectFolderRemoval {
    pub project_path: String,
    pub worktree_paths: Vec<String>,
    /// Whether `worktree_paths` are all there are.
    pub worktree_paths_listed: bool,
    /// Whether the project's processes outlived the attempt to end them.
    pub reap_left_running: bool,
}

pub struct ProjectFolderRemover {
    pub folders: Rc<dyn ProjectFolders>,
    pub reports: Rc<dyn SentReports>,
    pub app: Rc<dyn AppState>,
    pub timers: Rc<Timers>,
    pub platform: Platform,
}

impl ProjectFolderRemover {
    /// `removeProjectFolder`: the folder it had to leave, if any. A link that may be left keeps nothing but itself:
    /// the removal takes a link out as a link and never enters what it cannot identify, so what a link points at is
    /// out of its reach.
    pub async fn remove(
        &self,
        removal: &ProjectFolderRemoval,
        signal: Option<&CancellationToken>,
    ) -> Option<ProjectFolderLeft> {
        let folder = self.platform.join(&[&removal.project_path, ".kangentic"]);
        let has_link = self
            .folders
            .delete_removed_worktrees(&removal.project_path)
            .await;
        let mut are_links_cleared = removal.worktree_paths_listed && !has_link;
        let once = RemoveWithRetryOptions::once();
        for worktree_path in &removal.worktree_paths {
            are_links_cleared &= self.folders.clear_links(worktree_path, &once).await;
        }
        if !self.folders.exists(&folder) {
            return None;
        }
        if !are_links_cleared {
            tracing::warn!("[PROJECT_DELETE] A link may be left in {folder}; removing the rest");
        }
        let started_at = self.timers.now_ms();
        let error = self.folders.remove(&folder, signal).await.err()?;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a time between two moments of one run"
        )]
        let ran_for = ran_for_bucket((self.timers.now_ms() - started_at) as i64);
        let holder_tree = self.folders.holder_tree(&folder).await;
        let blocked_by = self.folders.blocked_by(&error).await;
        if signal.is_some_and(CancellationToken::is_cancelled) || self.app.is_shutting_down() {
            return None;
        }
        let yes_or_no = |is_so| if is_so { "yes" } else { "no" };
        let is_reported = self.reports.report_and_tell(
            HANDLER_STEP,
            &error,
            &[("area", "projects"), ("step", "delete_kangentic_folder")],
            &[
                ("ran_for", ran_for.as_str()),
                ("holder_tree", holder_tree),
                ("reap_left_running", yes_or_no(removal.reap_left_running)),
                ("blocked_by", blocked_by.as_str()),
                ("links_cleared", yes_or_no(are_links_cleared)),
            ],
        );
        tracing::error!("[PROJECT_DELETE] Failed to remove {folder}: {error}");
        let failure = error.downcast_ref::<WorktreeError>();
        Some(ProjectFolderLeft {
            blocked_path: failure
                .and_then(|failure| blocked_path_inside(&folder, failure, self.platform)),
            path: folder,
            reported: is_reported,
        })
    }
}

impl fmt::Debug for ProjectFolderRemover {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProjectFolderRemover")
            .finish_non_exhaustive()
    }
}

/// `ProjectDeletion`
struct ProjectDeletion {
    project_path: String,
    signal: CancellationToken,
    done: CancellationToken,
}

/// An error cannot be copied, so all who wait for a deletion share the one it failed with.
type Deleting = LocalBoxFuture<'static, Result<ProjectDeleteResult, Rc<WorkflowError>>>;

/// `projectDeletions`, by the id of the project. Whoever waits for a deletion holds it, and this list does not.
type DeletionsById = Rc<RefCell<HashMap<String, WeakShared<Deleting>>>>;

/// A project that is being deleted, until this is dropped.
struct BeingDeleted {
    project_id: String,
    by_id: DeletionsById,
}

impl Drop for BeingDeleted {
    fn drop(&mut self) {
        self.by_id.borrow_mut().remove(&self.project_id);
    }
}

/// `deletionsInProgress` and `projectDeletions`. The app has one.
#[derive(Clone)]
pub struct ProjectDeletions {
    running: Rc<RefCell<Vec<Rc<ProjectDeletion>>>>,
    by_id: DeletionsById,
    platform: Platform,
}

/// A deletion that runs. It is over when this is dropped.
struct Running {
    deletions: ProjectDeletions,
    deletion: Rc<ProjectDeletion>,
}

impl Drop for Running {
    fn drop(&mut self) {
        let mut running = self.deletions.running.borrow_mut();
        running.retain(|deletion| !Rc::ptr_eq(deletion, &self.deletion));
        self.deletion.done.cancel();
    }
}

impl ProjectDeletions {
    #[must_use]
    pub fn new(platform: Platform) -> Self {
        Self {
            running: Rc::default(),
            by_id: Rc::default(),
            platform,
        }
    }

    /// Runs the deletion of a project, or waits for the one that is under way. Both get its answer.
    ///
    /// # Errors
    /// That of the deletion, in a [`WorkflowError::Shared`].
    pub async fn once(
        &self,
        project_id: &str,
        run: impl Future<Output = Result<ProjectDeleteResult, Failure>> + 'static,
    ) -> Result<ProjectDeleteResult, Failure> {
        let under_way = self.by_id.borrow().get(project_id).cloned();
        let deletion = under_way
            .and_then(|deletion| deletion.upgrade())
            .unwrap_or_else(|| self.begin(project_id, run));
        Ok(deletion.await.map_err(WorkflowError::Shared)?)
    }

    fn begin(
        &self,
        project_id: &str,
        run: impl Future<Output = Result<ProjectDeleteResult, Failure>> + 'static,
    ) -> Shared<Deleting> {
        let being_deleted = BeingDeleted {
            project_id: project_id.to_owned(),
            by_id: self.by_id.clone(),
        };
        let deleting: Deleting = Box::pin(async move {
            // Also when it fails, and when nobody waits for it any more.
            let _being_deleted = being_deleted;
            run.await
                .map_err(|error| Rc::new(WorkflowError::App(error)))
        });
        let deletion = deleting.shared();
        if let Some(listed) = deletion.downgrade() {
            self.by_id
                .borrow_mut()
                .insert(project_id.to_owned(), listed);
        }
        deletion
    }

    /// Whether the project is being deleted. Its row is still there for most of that time.
    #[must_use]
    pub fn is_deleting(&self, project_id: &str) -> bool {
        self.by_id.borrow().contains_key(project_id)
    }

    /// `trackProjectDeletion`: runs a deletion that [`settle`](Self::settle) can call off and wait for.
    pub async fn track<Answer>(
        &self,
        project_path: &str,
        run: impl AsyncFnOnce(CancellationToken) -> Answer,
    ) -> Answer {
        let deletion = Rc::new(ProjectDeletion {
            project_path: project_path.to_owned(),
            signal: CancellationToken::new(),
            done: CancellationToken::new(),
        });
        self.running.borrow_mut().push(deletion.clone());
        let running = Running {
            deletions: self.clone(),
            deletion,
        };
        run(running.deletion.signal.clone()).await
    }

    /// `settleProjectDeletion`: calls off every deletion at this path, and waits until each has ended.
    pub async fn settle(&self, project_path: &str) {
        let running = self.running.borrow().clone();
        let here = running
            .into_iter()
            .filter(|deletion| is_same_path(&deletion.project_path, project_path, self.platform));
        let ends: Vec<_> = here
            .map(|deletion| {
                deletion.signal.cancel();
                deletion.done.clone().cancelled_owned()
            })
            .collect();
        join_all(ends).await;
    }
}

impl fmt::Debug for ProjectDeletions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProjectDeletions")
            .field("running", &self.running.borrow().len())
            .finish_non_exhaustive()
    }
}
