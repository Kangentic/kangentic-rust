//! `task-git.ts`: the worktree or the branch that a task's agent starts in, and what the user hears of it.
//!
//! The original's file is in parts: whose agent works in a folder is in [`crate::worktrees::directory_occupant`], and the
//! errors of a start are in [`crate::agents::spawn_failure`].

mod checkout;
mod drift;
pub mod notices;
pub mod outside;
mod spare;
pub(crate) mod system;
mod worktree;

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_activity_tracking::Timers;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use kangentic_agent_common::shared::abort_utils::AbortError;
use kangentic_db_repositories::{RepositoryError, TaskRepository};
use kangentic_git_core::process::fetch_throttle::{
    FetchFailureReason, FetchIfStaleOutcome, FetchedBranch,
};
use kangentic_git_worktrees::WorktreeError;
use kangentic_git_worktrees::create::spare_worktree::SpareProjectHooks;
use kangentic_i18n::{Locale, text};
use kangentic_shared_types::{SpawnWarningKind, Task};
use kangentic_transition_engine::project_rows::ProjectRows;
use kangentic_transition_engine::spawn::spawn_progress::SpawnProgress;
use kangentic_workflows::agent::agent_app::{Background, Settings};
use tokio_util::sync::CancellationToken;

use crate::app::{Reports, Sessions};
use crate::messages::exit_message_carry::MessageHolder;
use crate::projects::project_repos::ProjectRepos;
use crate::tasks::task_profile::BoardProfileList;
use notices::{SpawnNotices, SpawnWarning};
use outside::{SpareClaims, TaskWorktrees};

pub use checkout::CheckoutOptions;
pub use worktree::{EnsureOptions, InitScriptMode, LaunchEarly};

/// The caller's task. What a start learns about it is written there too, as in the original.
pub type SharedTask = Rc<RefCell<Task>>;

/// The hooks of the project at a path.
pub type HooksOfProject = Rc<dyn Fn(&str) -> Arc<dyn SpareProjectHooks>>;

/// The worktrees made ahead of time.
#[derive(Clone)]
pub struct Spares {
    pub pool: Rc<dyn SpareClaims>,
    /// `spareHooksFor`, for the project in this folder.
    pub hooks: HooksOfProject,
}

/// Where a task's agent works.
#[derive(Clone)]
pub struct TaskGit {
    pub repos: ProjectRepos,
    pub settings: Rc<dyn Settings>,
    pub profiles: Rc<dyn BoardProfileList>,
    pub sessions: Rc<dyn Sessions>,
    pub worktrees: Rc<dyn TaskWorktrees>,
    /// `None` where none are made.
    pub spares: Option<Spares>,
    pub files: Arc<dyn Files>,
    pub platform: Platform,
    pub progress: Rc<SpawnProgress>,
    pub notices: Rc<SpawnNotices>,
    pub messages: Rc<dyn MessageHolder>,
    pub timers: Rc<Timers>,
    pub background: Rc<dyn Background>,
    pub reports: Rc<dyn Reports>,
    pub locale: Rc<dyn Fn() -> Locale>,
}

/// A text of a task that is missing when it is empty.
fn filled(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

/// `throwIfAborted`
fn throw_if_aborted(signal: Option<&CancellationToken>) -> Result<(), WorktreeError> {
    match signal {
        Some(signal) if signal.is_cancelled() => Err(AbortError.into()),
        _ => Ok(()),
    }
}

/// An error of the board or of the project list.
fn of_the_app(error: impl Into<RepositoryError>) -> WorktreeError {
    WorktreeError::Outside(Arc::new(error.into()))
}

fn read_tasks<Answer>(
    rows: &Rc<dyn ProjectRows>,
    work: impl FnOnce(&TaskRepository<'_>) -> Result<Answer, RepositoryError>,
) -> Result<Answer, WorktreeError> {
    rows.read(|connection, stamps| work(&TaskRepository::new(connection, stamps)))
        .map_err(of_the_app)
}

/// What a fetch of a base belongs to.
#[derive(Clone, Copy)]
struct FetchOf<'a> {
    task: &'a Task,
    base_branch: &'a str,
    project_id: Option<&'a str>,
    /// Of a start that has gone on without waiting for it.
    probe_generation: Option<u64>,
}

impl TaskGit {
    /// `resolveEffectiveBaseBranch`
    #[must_use]
    pub fn effective_base_branch(&self, task: &Task, project_path: &str) -> String {
        filled(task.base_branch.as_deref()).map_or_else(
            || self.settings.default_base_branch(project_path),
            str::to_owned,
        )
    }

    /// `makeBaseFetchOutcomeHandler`: says that the base could not be fetched.
    fn on_base_fetched(&self, fetch: FetchOf<'_>, outcome: &FetchIfStaleOutcome) {
        use FetchFailureReason::{Abort, Auth, BranchMissing, Network, NoRemote, Other, Timeout};

        let FetchIfStaleOutcome::Failed { reason, .. } = outcome else {
            return;
        };
        if matches!(reason, Abort | NoRemote | BranchMissing) {
            return;
        }
        let task = fetch.task;
        self.progress
            .set_stale_note(&task.id, "base fetch failed", fetch.probe_generation);
        let (title, base) = (task.title.as_str(), fetch.base_branch);
        let message = match reason {
            Timeout => text!(
                "\"{taskTitle}\": could not fetch latest \"{baseBranch}\" from origin (fetch timed out). Starting from the last fetched state.",
                taskTitle = title,
                baseBranch = base
            ),
            Auth => text!(
                "\"{taskTitle}\": could not fetch latest \"{baseBranch}\" from origin (authentication failed). Starting from the last fetched state.",
                taskTitle = title,
                baseBranch = base
            ),
            Network => text!(
                "\"{taskTitle}\": could not fetch latest \"{baseBranch}\" from origin (network unreachable). Starting from the last fetched state.",
                taskTitle = title,
                baseBranch = base
            ),
            Other | Abort | NoRemote | BranchMissing => return,
        };
        let warning = SpawnWarning {
            message: &message.in_language((self.locale)()),
            project_id: fetch.project_id,
            cooldown_key: reason.as_str(),
            kind: SpawnWarningKind::BaseNotRefreshed,
        };
        self.notices.spawn_warning(task, warning);
    }

    /// `fetchIfStale`, with its outcome told.
    async fn fetch(
        &self,
        project_path: &str,
        fetch: FetchOf<'_>,
        signal: Option<&CancellationToken>,
    ) -> FetchedBranch {
        let fetching = self
            .worktrees
            .fetch(project_path, fetch.base_branch, signal.cloned());
        let fetched = fetching.await;
        self.on_base_fetched(fetch, &fetched.outcome);
        fetched
    }
}

impl fmt::Debug for TaskGit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("TaskGit").finish_non_exhaustive()
    }
}
