//! `ensureTaskBranchCheckout`: the branch of a task that works in the project's own folder.

use kangentic_git_core::history::base_ref::BaseRef;
use kangentic_git_core::process::git_checks::is_auto_generated_branch;
use kangentic_git_core::worktree::worktree_errors::GitUserStateError;
use kangentic_git_worktrees::WorktreeError;
use kangentic_git_worktrees::git::git_queue::GitQueuePriority;
use kangentic_shared_domain::js;
use kangentic_shared_types::Task;
use tokio_util::sync::CancellationToken;

use super::outside::{BranchPlace, Held, LockRequest, OnProgress, OnWaitProgress};
use super::{FetchOf, TaskGit, filled, throw_if_aborted};
use crate::worktrees::directory_occupant::assert_no_other_agent;

#[derive(Clone, Default)]
pub struct CheckoutOptions {
    pub signal: Option<CancellationToken>,
    pub on_progress: Option<OnProgress>,
    pub on_wait_progress: Option<OnWaitProgress>,
    pub project_id: Option<String>,
}

/// One checkout, in the folder of one project.
struct Checkout<'a> {
    git: &'a TaskGit,
    task: &'a Task,
    project_path: &'a str,
    options: &'a CheckoutOptions,
}

impl TaskGit {
    /// `ensureTaskBranchCheckout`. Does nothing for a task with a worktree, or with no branch of its own.
    ///
    /// # Errors
    /// [`BranchCheckoutBlockedError`](crate::worktrees::directory_occupant::BranchCheckoutBlockedError) when another agent works
    /// in the folder. Otherwise what git fails with.
    pub async fn ensure_branch_checkout(
        &self,
        task: &Task,
        project_path: Option<&str>,
        options: &CheckoutOptions,
    ) -> Result<(), WorktreeError> {
        throw_if_aborted(options.signal.as_ref())?;
        let Some(project_path) = filled(project_path) else {
            return Ok(());
        };
        if filled(task.worktree_path.as_deref()).is_some()
            || !self.worktrees.is_git_repo(project_path).await
        {
            return Ok(());
        }
        let own_branch = filled(task.branch_name.as_deref())
            .filter(|branch| !is_auto_generated_branch(branch, &task.id, &task.title));
        let base_branch = filled(task.base_branch.as_deref());
        let checkout = Checkout {
            git: self,
            task,
            project_path,
            options,
        };
        match (own_branch, base_branch) {
            (None, None) => Ok(()),
            _ if !self.worktrees.has_commits(project_path).await? => Ok(()),
            (Some(branch), _) => checkout.own_branch(branch).await,
            (None, Some(base_branch)) => checkout.base_branch(base_branch).await,
        }
    }
}

impl Checkout<'_> {
    fn progress(&self, phase: &str) {
        if let Some(on_progress) = &self.options.on_progress {
            on_progress(phase);
        }
    }

    fn assert_no_other_agent(&self) -> Result<(), WorktreeError> {
        let git = self.git;
        assert_no_other_agent(
            &*git.sessions,
            &git.repos,
            git.platform,
            &self.task.id,
            self.project_path,
        )
    }

    async fn lock(&self) -> Result<Held, WorktreeError> {
        let request = LockRequest {
            priority: GitQueuePriority::User,
            label: format!("checkout-branch:{}", js::first_units(&self.task.id, 8)),
            on_wait_progress: self.options.on_wait_progress.clone(),
        };
        self.git.worktrees.lock(self.project_path, request).await
    }

    /// Where the branch is after a fetch.
    async fn fetch(&self, branch: &str) -> String {
        let fetch = FetchOf {
            task: self.task,
            base_branch: branch,
            project_id: self.options.project_id.as_deref(),
            probe_generation: None,
        };
        let signal = self.options.signal.as_ref();
        self.git
            .fetch(self.project_path, fetch, signal)
            .await
            .start_point
    }

    /// Fetches the branch while no other agent works here, and looks again before anything is switched.
    async fn fetch_alone(&self, branch: &str) -> Result<String, WorktreeError> {
        self.assert_no_other_agent()?;
        self.progress("fetching");
        let fetched = self.fetch(branch).await;
        self.progress("switching-branch");
        throw_if_aborted(self.options.signal.as_ref())?;
        self.assert_no_other_agent()?;
        Ok(fetched)
    }

    async fn run_git(&self, args: &[&str]) -> Result<String, WorktreeError> {
        self.git.worktrees.git(self.project_path, args).await
    }

    async fn resolves(&self, reference: &str) -> bool {
        let worktrees = &self.git.worktrees;
        worktrees
            .ref_resolves_locally(self.project_path, reference)
            .await
    }

    async fn switch_to(&self, branch: &str) -> Result<(), WorktreeError> {
        let manager = self.git.worktrees.manager(self.project_path).await?;
        manager.checkout_branch(branch).await
    }

    /// Takes over what was fetched. A branch that went its own way stays as it is.
    async fn fast_forward(&self, branch: &str, fetched: &str) {
        if fetched == format!("origin/{branch}") && self.resolves(fetched).await {
            // Git refuses a branch that has gone its own way, and it stays as it is.
            let _ = self.run_git(&["merge", "--ff-only", fetched]).await;
        }
    }

    async fn own_branch(&self, branch: &str) -> Result<(), WorktreeError> {
        let _held = self.lock().await?;
        let fetched = self.fetch_alone(branch).await?;
        let worktrees = &self.git.worktrees;
        let place = worktrees.place_of_branch(self.project_path, branch).await;
        let start_point = match place {
            BranchPlace::Here => None,
            BranchPlace::OnOrigin => Some(format!("origin/{branch}")),
            BranchPlace::Nowhere => Some(self.start_point(branch, &fetched).await),
        };
        if let Some(start_point) = start_point {
            self.run_git(&["branch", branch, &start_point]).await?;
        }
        self.switch_to(branch).await?;
        if place == BranchPlace::Here {
            self.fast_forward(branch, &fetched).await;
        }
        Ok(())
    }

    /// Where a branch that is nowhere yet begins.
    async fn start_point(&self, branch: &str, fetched_branch: &str) -> String {
        let (git, project_path) = (self.git, self.project_path);
        let base_branch = git.effective_base_branch(self.task, project_path);
        let base_ref = git
            .worktrees
            .classify_base_ref(project_path, &base_branch)
            .await;
        if let Some(start_point) = base_ref.fixed_start_point() {
            return start_point.to_owned();
        }
        let fetched_base = if base_branch == branch {
            fetched_branch.to_owned()
        } else {
            self.fetch(&base_branch).await
        };
        let local_sha = match base_ref {
            BaseRef::Branch { local_sha, .. } => local_sha,
            _ => None,
        };
        if fetched_base == format!("origin/{base_branch}") && self.resolves(&fetched_base).await {
            let preferred =
                git.worktrees
                    .preferred_start_point(project_path, &base_branch, local_sha);
            return preferred.await.unwrap_or(fetched_base);
        }
        if filled(local_sha.as_deref()).is_some() {
            format!("refs/heads/{base_branch}")
        } else {
            base_branch
        }
    }

    async fn base_branch(&self, base_branch: &str) -> Result<(), WorktreeError> {
        let worktrees = &self.git.worktrees;
        let base_ref = worktrees
            .classify_base_ref(self.project_path, base_branch)
            .await;
        let fixed = match base_ref {
            BaseRef::Tag { .. } => Some("tag"),
            BaseRef::Commit { .. } => Some("commit"),
            BaseRef::Branch { .. } | BaseRef::Unresolved => None,
        };
        if let Some(kind) = fixed {
            let message = format!(
                "Cannot check out '{base_branch}' in the project folder: it is a {kind}, not a branch. Give the \
                 task a branch name, or run it in a worktree."
            );
            return Err(GitUserStateError::new(message, None).into());
        }
        let manager = worktrees.manager(self.project_path).await?;
        let _held = self.lock().await?;
        let fetched = self.fetch_alone(base_branch).await?;
        manager.checkout_branch(base_branch).await?;
        self.fast_forward(base_branch, &fetched).await;
        Ok(())
    }
}
