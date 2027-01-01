//! The computer's git, and the branches of a project.

use std::error::Error;
use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_git_core::process::git_command_error::{
    dubious_ownership_refusal_text, is_not_a_repository_error,
};
use kangentic_git_core::process::git_detector::{GitDetector, GitInfo};
use kangentic_git_worktrees::git::git_queue::GitLockOptions;
use kangentic_git_worktrees::{WorktreeError, Worktrees};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    GitBranchChoice, GitDetectResult, GitResolveRefFailure, GitResolveRefResult, Is,
};
use serde_json::Value;

use crate::app::{Failure, HANDLER_STEP, ProjectRepos, Reports};

/// `MAX_TYPED_REF_LENGTH`: a longer text is no ref, and no command line takes it.
const MAX_TYPED_REF_LENGTH: usize = 1024;

/// Git, for the questions a page has.
pub trait ProjectGit {
    /// `gitDetector.invalidateCache`
    fn forget_found(&self);

    /// `gitDetector.detect`
    fn detect(&self) -> LocalBoxFuture<'static, GitInfo>;

    /// `isProjectGitRepo`: one on a host always counts.
    fn is_project_repo(&self, project_path: &str) -> LocalBoxFuture<'static, bool>;

    /// `isGitRepo`
    fn is_repo(&self, project_path: &str) -> LocalBoxFuture<'static, bool>;

    /// `remoteGitRunnerFor(projectPath) !== null`: the project is on a host.
    fn is_on_host(&self, project_path: &str) -> bool;

    /// `new WorktreeManager(projectPath).listBranchChoices()`
    fn branches(
        &self,
        project_path: &str,
    ) -> LocalBoxFuture<'static, Result<Vec<GitBranchChoice>, WorktreeError>>;

    /// `resolveRefForDisplay`
    fn resolve_ref(
        &self,
        project_path: &str,
        reference: &str,
    ) -> LocalBoxFuture<'static, GitResolveRefResult>;

    /// `resolveRefForDisplay(projectPath, ref, { fetchTag: true })` in the project's git queue, because it may
    /// fetch.
    fn resolve_ref_and_fetch_tag(
        &self,
        project_path: &str,
        reference: &str,
    ) -> LocalBoxFuture<'static, Result<GitResolveRefResult, WorktreeError>>;
}

/// The running app's own.
#[derive(Clone)]
pub struct AppProjectGit {
    pub detector: Rc<GitDetector>,
    pub worktrees: Worktrees,
}

impl ProjectGit for AppProjectGit {
    fn forget_found(&self) {
        self.detector.invalidate_cache();
    }

    fn detect(&self) -> LocalBoxFuture<'static, GitInfo> {
        let detector = self.detector.clone();
        Box::pin(async move { detector.detect().await })
    }

    fn is_project_repo(&self, project_path: &str) -> LocalBoxFuture<'static, bool> {
        let (worktrees, path) = (self.worktrees.clone(), project_path.to_owned());
        Box::pin(async move { worktrees.git().is_project_git_repo(&path).await })
    }

    fn is_repo(&self, project_path: &str) -> LocalBoxFuture<'static, bool> {
        let (worktrees, path) = (self.worktrees.clone(), project_path.to_owned());
        Box::pin(async move { worktrees.git().is_git_repo(&path).await })
    }

    fn is_on_host(&self, project_path: &str) -> bool {
        self.worktrees
            .git()
            .remote_git_runner_for(project_path)
            .is_some()
    }

    fn branches(
        &self,
        project_path: &str,
    ) -> LocalBoxFuture<'static, Result<Vec<GitBranchChoice>, WorktreeError>> {
        let (worktrees, path) = (self.worktrees.clone(), project_path.to_owned());
        Box::pin(async move { worktrees.manager(&path).await?.list_branch_choices().await })
    }

    fn resolve_ref(
        &self,
        project_path: &str,
        reference: &str,
    ) -> LocalBoxFuture<'static, GitResolveRefResult> {
        let worktrees = self.worktrees.clone();
        let (path, reference) = (project_path.to_owned(), reference.to_owned());
        Box::pin(async move {
            let git = worktrees.git();
            git.resolve_ref_for_display(&path, &reference, false).await
        })
    }

    fn resolve_ref_and_fetch_tag(
        &self,
        project_path: &str,
        reference: &str,
    ) -> LocalBoxFuture<'static, Result<GitResolveRefResult, WorktreeError>> {
        let worktrees = self.worktrees.clone();
        let (path, reference) = (project_path.to_owned(), reference.to_owned());
        let resolve = move || async move {
            let git = worktrees.git();
            Ok(git.resolve_ref_for_display(&path, &reference, true).await)
        };
        let options = GitLockOptions::default();
        Box::pin(self.worktrees.with_git_lock(project_path, options, resolve))
    }
}

impl fmt::Debug for AppProjectGit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppProjectGit")
            .finish_non_exhaustive()
    }
}

/// The messages about git that belong to no task.
#[derive(Clone)]
pub struct GitMessages {
    pub repos: ProjectRepos,
    pub git: Rc<dyn ProjectGit>,
    pub reports: Rc<dyn Reports>,
}

fn unresolved(reason: GitResolveRefFailure, error: &str) -> GitResolveRefResult {
    GitResolveRefResult::Failed {
        ok: Is,
        reason,
        error: error.to_owned(),
    }
}

/// The error itself, which is git's own when git refused.
fn thrown(error: &WorktreeError) -> &(dyn Error + 'static) {
    match error {
        WorktreeError::Git(error) => error,
        other => other,
    }
}

impl GitMessages {
    /// `IPC.GIT_DETECT`
    pub async fn detect(&self, force_refresh: Option<bool>) -> GitDetectResult {
        if force_refresh == Some(true) {
            self.git.forget_found();
        }
        let found = self.git.detect().await;
        GitDetectResult {
            found: found.found,
            path: found.path,
            version: found.version,
            meets_minimum: found.meets_minimum,
        }
    }

    /// `branchProjectPath`: the folder of the project, and of the open one without an id.
    fn project_path(&self, project_id: Option<&str>) -> Result<Option<String>, Failure> {
        let other =
            project_id.filter(|id| !id.is_empty() && self.repos.open.id().as_deref() != Some(id));
        let path = match other {
            Some(id) => self.repos.projects.get(id)?.map(|project| project.path),
            None => self.repos.open.path(),
        };
        Ok(super::filled(path))
    }

    /// `IPC.GIT_LIST_BRANCHES`. A project without git has none.
    ///
    /// # Errors
    /// A refusal when git does not trust the owner of the folder, and when the projects cannot be read.
    pub async fn list_branches(
        &self,
        project_id: Option<&str>,
    ) -> Result<Vec<GitBranchChoice>, Failure> {
        let Some(path) = self.project_path(project_id)? else {
            return Ok(Vec::new());
        };
        if !self.git.is_project_repo(&path).await {
            return Ok(Vec::new());
        }
        let error = match self.git.branches(&path).await {
            Ok(branches) => return Ok(branches),
            Err(error) => error,
        };
        let cause = thrown(&error);
        if self.git.is_on_host(&path) && is_not_a_repository_error(cause) {
            return Ok(Vec::new());
        }
        let tags = [("area", "system"), ("step", "branch_list")];
        self.reports.report(HANDLER_STEP, cause, &tags, &[]);
        match dubious_ownership_refusal_text(cause).map(str::to_owned) {
            Some(refusal) => Err(RefusalError::with_cause(refusal, error).into()),
            None => Ok(Vec::new()),
        }
    }

    /// `IPC.GIT_RESOLVE_REF`: what the user typed as a base. The page may send anything.
    ///
    /// # Errors
    /// When the projects cannot be read, or the project's git queue was cleared.
    pub async fn resolve_ref(
        &self,
        reference: &Value,
        project_id: &Value,
        options: &Value,
    ) -> Result<GitResolveRefResult, Failure> {
        let reference = reference.as_str().unwrap_or_default();
        if js::trim(reference).is_empty() {
            return Ok(unresolved(
                GitResolveRefFailure::Empty,
                "Type a branch, tag or commit.",
            ));
        }
        if reference.encode_utf16().count() > MAX_TYPED_REF_LENGTH {
            return Ok(unresolved(
                GitResolveRefFailure::NotABase,
                "Not a branch, tag or commit SHA.",
            ));
        }
        let no_repo = || {
            unresolved(
                GitResolveRefFailure::NotARepo,
                "This project is not a git repository.",
            )
        };
        let Some(path) = self.project_path(project_id.as_str())? else {
            return Ok(no_repo());
        };
        if !self.git.is_repo(&path).await {
            return Ok(no_repo());
        }
        if options["fetchTag"] == true {
            return Ok(self.git.resolve_ref_and_fetch_tag(&path, reference).await?);
        }
        Ok(self.git.resolve_ref(&path, reference).await)
    }
}

impl fmt::Debug for GitMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("GitMessages")
            .finish_non_exhaustive()
    }
}
