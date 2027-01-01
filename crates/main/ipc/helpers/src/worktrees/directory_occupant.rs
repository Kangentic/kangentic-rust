//! `findLiveSessionInDirectory` of `task-git.ts`: whose agent works in a folder.

use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_git_worktrees::WorktreeError;
use kangentic_shared_domain::js;
use kangentic_shared_domain::sessions::is_shell_pane_session;
use kangentic_shared_types::{Session, SessionStatus};

use crate::app::Sessions;
use crate::projects::project_repos::ProjectRepos;

/// Who keeps a branch from being checked out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Blocker {
    Task { title: Option<String> },
    CommandTerminal,
}

/// `BranchCheckoutBlockedError`: a checkout would change the files under another task's agent. The user's to fix.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("Cannot switch branches in {directory}: {} is already running an agent there. {}", self.blocker_name(), self.remedy())]
pub struct BranchCheckoutBlockedError {
    pub directory: String,
    pub blocking_task_id: String,
    pub blocker: Blocker,
}

impl BranchCheckoutBlockedError {
    /// `error.name`
    pub const NAME: &'static str = "BranchCheckoutBlockedError";

    fn blocker_name(&self) -> String {
        match &self.blocker {
            Blocker::CommandTerminal => "a Command Terminal".to_owned(),
            Blocker::Task { title: Some(title) } if !title.is_empty() => format!("\"{title}\""),
            Blocker::Task { .. } => format!("task {}", js::first_units(&self.blocking_task_id, 8)),
        }
    }

    const fn remedy(&self) -> &'static str {
        match self.blocker {
            Blocker::CommandTerminal => {
                "Close that terminal, or enable worktree mode so each task gets its own checkout."
            }
            Blocker::Task { .. } => {
                "Stop that task, or enable worktree mode so each task gets its own checkout."
            }
        }
    }
}

/// The task whose agent works in a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Occupant {
    pub task_id: String,
    /// A Command Terminal, which has no task.
    pub is_transient: bool,
}

/// `isSameDirectory`
fn is_same_directory(platform: Platform, first: &str, second: &str) -> bool {
    let relative = platform.relative(&platform.resolve(&[first]), &platform.resolve(&[second]));
    relative.is_empty()
}

/// `findLiveSessionInDirectory`: a session that runs or waits in a folder. The agent of a workflow and a shell pane
/// do not count, and neither does `exclude_task_id`.
#[must_use]
pub fn find_live_session_in_directory(
    sessions: &dyn Sessions,
    platform: Platform,
    directory: &str,
    exclude_task_id: Option<&str>,
) -> Option<Occupant> {
    let is_there = |session: &Session| {
        let designs_for = session.design_agent_for.as_ref().and_then(Option::as_ref);
        let workflow_id = session.workflow_id.as_ref().and_then(Option::as_deref);
        exclude_task_id != Some(designs_for.unwrap_or(&session.task_id))
            && workflow_id.is_none_or(str::is_empty)
            && !is_shell_pane_session(session)
            && matches!(
                session.status,
                SessionStatus::Running | SessionStatus::Queued
            )
            && !session.cwd.is_empty()
            && is_same_directory(platform, &session.cwd, directory)
    };
    let session = sessions.list().into_iter().find(is_there)?;
    let designs_for = session
        .design_agent_for
        .flatten()
        .filter(|task_id| !task_id.is_empty());
    Some(match designs_for {
        Some(task_id) => Occupant {
            task_id,
            is_transient: false,
        },
        None => Occupant {
            task_id: session.task_id,
            is_transient: session.transient == Some(true),
        },
    })
}

/// `assertNoOtherAgentInDirectory`
///
/// # Errors
/// [`BranchCheckoutBlockedError`] when the agent of another task works there.
pub(crate) fn assert_no_other_agent(
    sessions: &dyn Sessions,
    repos: &ProjectRepos,
    platform: Platform,
    task_id: &str,
    directory: &str,
) -> Result<(), WorktreeError> {
    let Some(occupant) =
        find_live_session_in_directory(sessions, platform, directory, Some(task_id))
    else {
        return Ok(());
    };
    let blocker = if occupant.is_transient {
        Blocker::CommandTerminal
    } else {
        // Kept from the original: it looks in the project that is open, which need not be the task's.
        let repos = repos.of(None).ok();
        let task =
            repos.and_then(|repos| repos.tasks().get_by_id(&occupant.task_id).ok().flatten());
        Blocker::Task {
            title: task.map(|task| task.title),
        }
    };
    Err(WorktreeError::Outside(Arc::new(
        BranchCheckoutBlockedError {
            directory: directory.to_owned(),
            blocking_task_id: occupant.task_id,
            blocker,
        },
    )))
}
