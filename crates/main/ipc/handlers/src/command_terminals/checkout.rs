//! The branch a new Command Terminal starts on.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_git_core::Git;
use kangentic_git_core::process::fetch_throttle::FetchOptions;
use kangentic_git_core::process::git_client::{GitClient, GitFileStatus};
use kangentic_git_worktrees::create::worktree_add::check_out_ref;
use kangentic_shared_domain::js;
use kangentic_shared_types::SessionStatus;
use tokio_util::sync::CancellationToken;

use super::CommandTerminals;
use super::start::StartCommandTerminalInput;
use crate::app::Failure;

/// `UNATTENDED_FETCH_TIMEOUT_MS`: the phone waits 10 seconds for its answer.
const UNATTENDED_FETCH_TIMEOUT: Duration = Duration::from_secs(5);
/// `UNATTENDED_GIT_BUDGET_MS`: after it, no step of git's begins. One that runs is not cut short, because that would
/// leave the folder between two branches.
const UNATTENDED_GIT_BUDGET_MS: f64 = 6_000.0;

/// Git, in the folder of a project.
pub trait StartCheckout {
    /// `rev-parse --abbrev-ref HEAD`, as git prints it.
    fn head(&self) -> LocalBoxFuture<'_, Result<String, Failure>>;

    /// The commit the folder is on, as far as the last answers of git tell. It asks nothing.
    fn commit(&self) -> Option<String>;

    /// `git status`, the changed files of it.
    fn status(&self) -> LocalBoxFuture<'_, Result<Vec<GitFileStatus>, Failure>>;

    /// `checkOutRef`
    fn check_out<'a>(&'a self, branch: &'a str) -> LocalBoxFuture<'a, Result<(), Failure>>;

    /// `git merge <start point> --ff-only`
    fn fast_forward<'a>(&'a self, start_point: &'a str) -> LocalBoxFuture<'a, Result<(), Failure>>;
}

pub trait StartGit {
    /// `gitAt`, which fails for a folder that is gone.
    fn at(
        &self,
        directory: &str,
    ) -> LocalBoxFuture<'static, Result<Rc<dyn StartCheckout>, Failure>>;

    /// `fetchIfStale`: where the branch starts from. With a signal nobody is there to answer git, so it asks
    /// nothing, and the fetch ends with the signal.
    fn fetch(
        &self,
        directory: &str,
        branch: &str,
        unattended: Option<CancellationToken>,
    ) -> LocalBoxFuture<'static, String>;
}

struct FolderGit {
    client: GitClient,
    directory: String,
    /// Forgotten before each step that may move the folder.
    commit: RefCell<Option<String>>,
}

impl StartCheckout for FolderGit {
    fn head(&self) -> LocalBoxFuture<'_, Result<String, Failure>> {
        Box::pin(async {
            // The commit costs no process of its own.
            let said = self
                .client
                .revparse(&["HEAD", "--abbrev-ref", "HEAD"])
                .await;
            if let Some((commit, branch)) = said.unwrap_or_default().split_once('\n') {
                self.commit.replace(Some(commit.trim().to_owned()));
                return Ok(branch.trim().to_owned());
            }
            Ok(self.client.revparse(&["--abbrev-ref", "HEAD"]).await?)
        })
    }

    fn commit(&self) -> Option<String> {
        self.commit.borrow().clone()
    }

    fn status(&self) -> LocalBoxFuture<'_, Result<Vec<GitFileStatus>, Failure>> {
        Box::pin(async { Ok(self.client.status().await?.files) })
    }

    fn check_out<'a>(&'a self, branch: &'a str) -> LocalBoxFuture<'a, Result<(), Failure>> {
        self.commit.take();
        Box::pin(async { Ok(check_out_ref(&self.client, &self.directory, branch, false).await?) })
    }

    fn fast_forward<'a>(&'a self, start_point: &'a str) -> LocalBoxFuture<'a, Result<(), Failure>> {
        Box::pin(async move {
            self.commit.take();
            self.client.merge(&[start_point, "--ff-only"]).await?;
            Ok(())
        })
    }
}

/// The git of this app.
#[derive(Clone)]
pub struct AppGit(pub Arc<Git>);

impl fmt::Debug for AppGit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("AppGit").finish_non_exhaustive()
    }
}

impl StartGit for AppGit {
    fn at(
        &self,
        directory: &str,
    ) -> LocalBoxFuture<'static, Result<Rc<dyn StartCheckout>, Failure>> {
        let git = self.0.clone();
        let directory = directory.to_owned();
        Box::pin(async move {
            let client = git.git_at(&directory).await?;
            let folder = FolderGit {
                client,
                directory,
                commit: RefCell::default(),
            };
            Ok(Rc::new(folder) as Rc<dyn StartCheckout>)
        })
    }

    fn fetch(
        &self,
        directory: &str,
        branch: &str,
        unattended: Option<CancellationToken>,
    ) -> LocalBoxFuture<'static, String> {
        let git = self.0.clone();
        let [directory, branch] = [directory, branch].map(str::to_owned);
        let options = FetchOptions {
            non_interactive: unattended.is_some(),
            signal: unattended,
        };
        Box::pin(async move {
            git.fetch_if_stale(&directory, &branch, options)
                .await
                .start_point
        })
    }
}

/// Where a terminal starts, and why it is not where it should be.
pub(super) struct StartBranch {
    pub branch: String,
    pub checkout_error: Option<String>,
    /// The commit the folder is on, when git has said it.
    pub commit: Option<String>,
}

impl StartBranch {
    /// It stays on the branch the folder is on.
    fn staying(branch: String, reason: impl fmt::Display) -> Self {
        let checkout_error = Some(format!("Staying on \"{branch}\": {reason}"));
        Self {
            branch,
            checkout_error,
            commit: None,
        }
    }

    fn on(branch: String) -> Self {
        Self {
            branch,
            checkout_error: None,
            commit: None,
        }
    }
}

/// `readCheckedOutBranch`: "unknown" for a folder that is no repository, or has no commit yet.
pub(super) async fn read_checked_out_branch(git: &dyn StartCheckout) -> String {
    match git.head().await {
        Ok(branch) => js::trim(&branch).to_owned(),
        Err(_) => "unknown".to_owned(),
    }
}

/// `hasTrackedChanges`: a checkout takes files along that git does not know.
async fn has_tracked_changes(git: &dyn StartCheckout) -> Result<bool, Failure> {
    let files = git.status().await?;
    Ok(files
        .iter()
        .any(|file| file.index != '?' && file.working_dir != '?'))
}

impl CommandTerminals {
    /// `projectRootIsShared`: whether another agent already works in the project's own folder. A task's worktree
    /// has a branch of its own.
    fn root_is_shared(&self, project_root: &str) -> bool {
        let platform = self.parts.disk.platform;
        let comparable = |path: &str| {
            let resolved = platform.resolve(&[path]);
            if platform.is_windows() {
                resolved.to_lowercase()
            } else {
                resolved
            }
        };
        let root = comparable(project_root);
        self.parts.sessions.list().iter().any(|session| {
            matches!(
                session.status,
                SessionStatus::Running | SessionStatus::Queued
            ) && comparable(&session.cwd) == root
        })
    }

    /// `checkOutStartBranch`: brings the folder to the branch, with what `origin` has of it. Whatever git cannot
    /// do leaves the terminal on the branch the folder is on. Only a folder that is gone fails the start.
    pub(super) async fn check_out_start_branch(
        &self,
        project_root: &str,
        input: &StartCommandTerminalInput,
    ) -> Result<StartBranch, Failure> {
        let git = self.parts.git.at(project_root).await?;
        let mut start = self.bring_to_branch(&*git, project_root, input).await?;
        start.commit = git.commit();
        Ok(start)
    }

    async fn bring_to_branch(
        &self,
        git: &dyn StartCheckout,
        project_root: &str,
        input: &StartCommandTerminalInput,
    ) -> Result<StartBranch, Failure> {
        let parts = &self.parts;
        let picked = input.branch.as_deref().filter(|branch| !branch.is_empty());
        let target = match picked {
            Some(branch) => branch.to_owned(),
            None => parts.settings.default_base_branch(project_root),
        };
        let deadline = parts.timers.now_ms() + UNATTENDED_GIT_BUDGET_MS;

        if input.unattended && self.root_is_shared(project_root) {
            let current = read_checked_out_branch(git).await;
            if current == target {
                return Ok(StartBranch::on(current));
            }
            let reason = format!(
                "another agent is running in the project folder, so this terminal did not switch to \"{target}\"."
            );
            return Ok(StartBranch::staying(current, reason));
        }

        let start_point = self
            .fetch_start(project_root, &target, input.unattended)
            .await;
        let is_late = || input.unattended && parts.timers.now_ms() > deadline;
        let moved = move_to_branch(git, &target, picked.is_some(), &start_point, &is_late).await;
        match moved {
            Ok(start) => Ok(start),
            Err(error) => {
                let branch = read_checked_out_branch(git).await;
                tracing::warn!("[COMMAND_TERMINAL] checkout of \"{target}\" failed: {error}");
                let reason = format!("git could not switch this terminal to \"{target}\".");
                Ok(StartBranch::staying(branch, reason))
            }
        }
    }

    async fn fetch_start(&self, project_root: &str, target: &str, unattended: bool) -> String {
        let parts = &self.parts;
        if !unattended {
            return parts.git.fetch(project_root, target, None).await;
        }
        let too_long = CancellationToken::new();
        let timer = parts.timers.after(UNATTENDED_FETCH_TIMEOUT, {
            let too_long = too_long.clone();
            move || too_long.cancel()
        });
        let start_point = parts.git.fetch(project_root, target, Some(too_long)).await;
        parts.timers.clear(timer);
        start_point
    }
}

async fn move_to_branch(
    git: &dyn StartCheckout,
    target: &str,
    is_picked: bool,
    start_point: &str,
    is_late: &dyn Fn() -> bool,
) -> Result<StartBranch, Failure> {
    let took_too_long = |current: String| {
        let reason = format!("git took too long, so this terminal did not switch to \"{target}\".");
        StartBranch::staying(current, reason)
    };
    let current = js::trim(&git.head().await?).to_owned();
    if current != target {
        if is_late() {
            return Ok(took_too_long(current));
        }
        // A checkout would take the user's changes along to a branch that nobody picked.
        if !is_picked && has_tracked_changes(git).await? {
            let reason = format!(
                "the working tree has uncommitted changes, so this terminal did not switch to \"{target}\"."
            );
            return Ok(StartBranch::staying(current, reason));
        }
        if is_late() {
            return Ok(took_too_long(current));
        }
        git.check_out(target).await?;
    }
    if start_point.starts_with("origin/") && !is_late() {
        // Git refuses when the folder has changes, or commits of its own. The terminal starts on what is there.
        let _ = git.fast_forward(start_point).await;
    }
    Ok(StartBranch::on(target.to_owned()))
}
