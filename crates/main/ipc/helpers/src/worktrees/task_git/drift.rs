//! `surfaceWorktreeBaseDrift`: whether the branch of a worktree that is used again is behind its base.

use kangentic_git_worktrees::WorktreeError;
use kangentic_git_worktrees::git::git_queue::GitQueuePriority;
use kangentic_shared_domain::js;
use tokio_util::sync::CancellationToken;

use super::outside::LockRequest;
use super::{FetchOf, SharedTask, TaskGit};

/// A look that goes on while the agent starts.
pub(super) struct DriftProbe {
    pub(super) task: SharedTask,
    pub(super) project_path: String,
    pub(super) signal: Option<CancellationToken>,
    pub(super) project_id: Option<String>,
    /// Of `beginSpawnStaleProbe`.
    pub(super) generation: u64,
}

impl TaskGit {
    /// Notes how far the branch is behind. A failure is not told to anyone.
    pub(super) async fn surface_base_drift(self, probe: DriftProbe) {
        // The card then has no note of how far it is behind.
        let _ = self.note_commits_behind(&probe).await;
    }

    async fn note_commits_behind(&self, probe: &DriftProbe) -> Result<(), WorktreeError> {
        let project_path = probe.project_path.as_str();
        let task_id = probe.task.borrow().id.clone();
        let request = LockRequest {
            priority: GitQueuePriority::Background,
            label: format!("drift-probe:{}", js::first_units(&task_id, 8)),
            on_wait_progress: None,
        };
        let _held = self.worktrees.lock(project_path, request).await?;
        self.progress.touch_stale_probe(&task_id);
        let task = probe.task.borrow().clone();
        let base_branch = self.effective_base_branch(&task, project_path);
        if self
            .worktrees
            .classify_base_ref(project_path, &base_branch)
            .await
            .is_fixed()
        {
            return Ok(());
        }
        let fetch = FetchOf {
            task: &task,
            base_branch: &base_branch,
            project_id: probe.project_id.as_deref(),
            probe_generation: Some(probe.generation),
        };
        self.fetch(project_path, fetch, probe.signal.as_ref()).await;
        let base_ref = format!("origin/{base_branch}");
        if !self
            .worktrees
            .ref_resolves_locally(project_path, &base_ref)
            .await
        {
            return Ok(());
        }
        let Some(worktree_path) = probe.task.borrow().worktree_path.clone() else {
            return Ok(());
        };
        let range = format!("{base_ref}...HEAD");
        let args = ["rev-list", "--left-right", "--count", range.as_str()];
        let counted = self
            .worktrees
            .git_briefly(&worktree_path, &args, probe.signal.clone());
        if let Some(behind) = js::parse_int(&counted.await?).filter(|behind| *behind > 0.0) {
            let note = format!("base {behind} behind");
            self.progress
                .set_stale_note(&task_id, &note, Some(probe.generation));
        }
        Ok(())
    }
}
