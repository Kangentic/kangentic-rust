//! `action-target.ts`: the checkout a commit or a push works in, and whether it may start there now.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kangentic_analytics::analytics::caught::Caught;
use kangentic_artifacts::artifacts::ArtifactError;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{SwimlaneRepository, TaskRepository};
use kangentic_git_core::{Git, GitError};
use kangentic_git_worktrees::Worktrees;
use kangentic_git_worktrees::git_queue::GitQueueClearedError;
use kangentic_git_worktrees::work_state::GitWorkDetail;
use kangentic_pty_lifecycle::turn_settled::{SessionTurns, is_turn_settled};
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_domain::git::{task_git_base, task_pr_head};
use kangentic_shared_domain::sessions::{
    find_live_command_terminal_session, is_design_agent_session,
};
use kangentic_shared_types::{
    GitActionTarget, GitWorkStateInput, PRState, Session, SessionStatus, SwimlaneRole, Task,
};
use thiserror::Error;

use super::actions::GitActionsReporter;
use crate::PrError;
use crate::linking::{PrLinks, filled};

/// Why a commit, a push or a pull request did not start, or broke off.
#[derive(Debug, Error)]
pub enum GitActionError {
    /// The app said no, in words the user reads.
    #[error(transparent)]
    Refused(#[from] RefusalError),
    /// Git could not be run.
    #[error(transparent)]
    Git(#[from] GitError),
    /// The board could not be read or written.
    #[error(transparent)]
    Board(#[from] ArtifactError),
    /// The platform failed in a way nobody expects.
    #[error(transparent)]
    Platform(#[from] PrError),
    /// A file could not be read or written.
    #[error(transparent)]
    Disk(#[from] std::io::Error),
    /// The project closed while a pull waited for another one's git.
    #[error(transparent)]
    QueueCleared(#[from] GitQueueClearedError),
    /// What runs or messages the agents failed.
    #[error(transparent)]
    Agents(Caught),
}

impl GitActionError {
    /// A failure of the crate of the automations. A refusal stays one.
    pub(crate) fn of_agents(error: kangentic_automations::app::Failure) -> Self {
        match error.downcast::<RefusalError>() {
            Ok(refusal) => Self::Refused(*refusal),
            Err(error) => Self::Agents(match error.downcast::<Caught>() {
                Ok(caught) => *caught,
                Err(error) => Caught::named("Error", &error.to_string()),
            }),
        }
    }
}

/// A refusal with this text.
pub(crate) fn refused(message: impl Into<String>) -> GitActionError {
    RefusalError::new(message).into()
}

/// The sessions, as a commit or a push asks for them.
pub trait GitActionSessions: SessionTurns + Send + Sync {
    /// `listSessions()`
    fn list(&self) -> Vec<Session>;

    /// `getSessionCommandCwd(sessionId)`: the folder on this computer that its agent works in.
    fn command_cwd(&self, session_id: &str) -> Option<String>;

    /// `findLiveSessionByTaskId(taskId)`: the id of the task's running or waiting session.
    fn live_session_of_task(&self, task_id: &str) -> Option<String>;

    /// `findLiveSessionInDirectory(context, directory)`: whether an agent runs or waits in this folder.
    fn has_live_session_in(&self, directory: &str) -> bool;
}

/// `resolveProjectDefaultBaseBranch(context, projectPath)`
pub type ProjectDefaultBaseBranch = Arc<dyn Fn(&str) -> String + Send + Sync>;

/// `ResolvedGitTarget`
#[derive(Debug, Clone)]
pub struct ResolvedGitTarget {
    /// What was asked for.
    pub target: GitActionTarget,
    /// Its project.
    pub project_id: String,
    /// The project's folder.
    pub project_path: String,
    /// The checkout to work in.
    pub directory: String,
    /// The task. A terminal has none.
    pub task: Option<Task>,
    /// The branch its work is compared with.
    pub base_branch: String,
    /// The agent that works there.
    pub session_id: Option<String>,
}

/// What git actions need of the rest of the app.
pub struct GitActionsParts {
    /// The links between tasks and pull requests, and what those need.
    pub links: PrLinks,
    /// The sessions.
    pub sessions: Arc<dyn GitActionSessions>,
    /// The branch the work of a project starts from.
    pub default_base_branch: ProjectDefaultBaseBranch,
    /// Reads what a checkout has to commit and push, and lets one git at a time change a repository.
    pub worktrees: Worktrees,
    /// `os.tmpdir()`, for the message of a commit.
    pub temp_directory: String,
    /// Where a defect goes.
    pub reports: Arc<GitActionsReporter>,
    /// `MOVE_MESSAGE_MAX_CHARS`: the longest message an agent is sent, in UTF-16 units.
    pub longest_message: usize,
}

/// Commits, pushes, stages and opens pull requests. One for the whole app, because it knows what runs where. A
/// clone is the same one.
#[derive(Clone)]
pub struct GitActions {
    inner: Arc<Inner>,
}

struct Inner {
    parts: GitActionsParts,
    /// The folders with a commit or a push in them.
    running: Mutex<HashSet<String>>,
    /// The turns of each folder where files are staged.
    staging: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

/// A commit or push that runs in a folder. It is over when this is dropped.
struct DirectoryAction<'actions> {
    actions: &'actions GitActions,
    key: String,
}

impl Drop for DirectoryAction<'_> {
    fn drop(&mut self) {
        self.actions.running().remove(&self.key);
    }
}

impl GitActions {
    /// Nothing runs yet.
    #[must_use]
    pub fn new(parts: GitActionsParts) -> Self {
        Self {
            inner: Arc::new(Inner {
                parts,
                running: Mutex::default(),
                staging: Mutex::default(),
            }),
        }
    }

    pub(crate) fn parts(&self) -> &GitActionsParts {
        &self.inner.parts
    }

    pub(super) fn git(&self) -> &Git {
        &self.parts().links.parts().git
    }

    fn running(&self) -> MutexGuard<'_, HashSet<String>> {
        // Nothing here panics halfway a change.
        self.inner
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn staging(&self) -> MutexGuard<'_, HashMap<String, Arc<tokio::sync::Mutex<()>>>> {
        self.inner
            .staging
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// `path.resolve(directory)`, by which a folder is known here.
    pub(super) fn key_of(&self, directory: &str) -> String {
        self.git().parts().platform.resolve(&[directory])
    }

    /// `resolveGitTarget(context, target, projectId)`
    ///
    /// # Errors
    /// When there is no such project or task, or the task is done or not started.
    pub fn resolve_git_target(
        &self,
        target: GitActionTarget,
        project_id: Option<&str>,
    ) -> Result<ResolvedGitTarget, GitActionError> {
        let links = &self.parts().links;
        let project = links.project_of(project_id)?;
        let (project_id, project_path) = project.ok_or_else(|| refused("No project is open"))?;
        let default_base = (self.parts().default_base_branch)(&project_path);

        let task_id = match &target {
            GitActionTarget::Terminal { slot } => {
                let sessions = self.parts().sessions.list();
                let session = find_live_command_terminal_session(&sessions, &project_id, slot);
                return Ok(ResolvedGitTarget {
                    session_id: session.map(|session| session.id.clone()),
                    target,
                    project_id,
                    directory: project_path.clone(),
                    project_path,
                    task: None,
                    base_branch: default_base,
                });
            }
            GitActionTarget::Task { task_id } => task_id,
        };
        let (task, role) = links.open_board(&project_id, |connection| {
            let task = TaskRepository::new(connection, &SystemStamps).get_by_id(task_id)?;
            let lane = match &task {
                Some(task) => SwimlaneRepository::new(connection, &SystemStamps)
                    .get_by_id(&task.swimlane_id)?,
                None => None,
            };
            Ok((task, lane.and_then(|lane| lane.role)))
        })??;
        let task = task.ok_or_else(|| refused("Task not found"))?;
        let is_in = |wanted: SwimlaneRole| role.as_ref().is_some_and(|role| *role == wanted);
        if task.archived_at.is_some() || is_in(SwimlaneRole::Done) {
            return Err(refused("This task is done"));
        }
        if is_in(SwimlaneRole::Todo) {
            return Err(refused("This task has not started"));
        }
        Ok(ResolvedGitTarget {
            directory: task
                .worktree_path
                .clone()
                .unwrap_or_else(|| project_path.clone()),
            base_branch: task_git_base(&task, &default_base).to_owned(),
            session_id: self.parts().sessions.live_session_of_task(&task.id),
            target,
            project_id,
            project_path,
            task: Some(task),
        })
    }

    /// `readTargetWork(resolved)`
    ///
    /// # Errors
    /// When git cannot read the checkout.
    pub async fn read_target_work(
        &self,
        resolved: &ResolvedGitTarget,
    ) -> Result<GitWorkDetail, GitError> {
        let task = resolved.task.as_ref();
        let input = GitWorkStateInput {
            worktree_path: Some(resolved.directory.clone()),
            project_path: resolved.project_path.clone(),
            base_branch: resolved.base_branch.clone(),
            cut_from_branch: Some(task.and_then(|task| task.resolved_base_branch.clone())),
            pushed_branch: Some(task.and_then(|task| task.pushed_branch.clone())),
            pr_merged: Some(task.is_some_and(|task| task.pr_state == Some(PRState::Merged.into()))),
            pr_head: Some(task.and_then(task_pr_head)),
        };
        self.parts().worktrees.read_git_work_detail(&input).await
    }

    /// Refuses a folder on this computer that is gone.
    pub(super) fn assert_folder_is_there(&self, directory: &str) -> Result<(), GitActionError> {
        let git = self.git();
        if git.remote_git_runner_for(directory).is_none() && !git.parts().files.exists(directory) {
            return Err(refused("The folder is gone"));
        }
        Ok(())
    }

    /// `assertTargetUsable(resolved, work)`: refuses a folder that is gone, a checkout with no branch, and a
    /// worktree on another branch than its task's.
    ///
    /// # Errors
    /// When it refuses.
    pub fn assert_target_usable(
        &self,
        resolved: &ResolvedGitTarget,
        branch: Option<&str>,
    ) -> Result<(), GitActionError> {
        self.assert_folder_is_there(&resolved.directory)?;
        let Some(branch) = branch else {
            return Err(refused("No branch is checked out"));
        };
        let own_branch = resolved.task.as_ref().and_then(|task| {
            filled(task.worktree_path.as_deref())?;
            filled(task.branch_name.as_deref())
        });
        if own_branch.is_some_and(|own_branch| own_branch != branch) {
            let message = format!("The worktree is on '{branch}', not this task's branch");
            return Err(refused(message));
        }
        Ok(())
    }

    /// `assertTargetReady(context, resolved, work)`: refuses also while an agent works in the folder.
    ///
    /// # Errors
    /// When it refuses.
    pub fn assert_target_ready(
        &self,
        resolved: &ResolvedGitTarget,
        branch: Option<&str>,
    ) -> Result<(), GitActionError> {
        self.assert_target_usable(resolved, branch)?;
        let sessions = &self.parts().sessions;
        let platform = self.git().parts().platform;
        let is_busy = sessions.list().into_iter().any(|session| {
            let is_of_workflow =
                filled(session.workflow_id.as_ref().and_then(Option::as_deref)).is_some();
            if session.status != SessionStatus::Running
                || is_of_workflow
                || is_design_agent_session(&session)
            {
                return false;
            }
            let folder = sessions
                .command_cwd(&session.id)
                .unwrap_or_else(|| session.cwd.clone());
            !folder.is_empty()
                && platform.relative(&folder, &resolved.directory).is_empty()
                && !is_turn_settled(&**sessions, &session.id, true)
        });
        if is_busy {
            return Err(refused(
                "The agent is working. Try again when its turn ends.",
            ));
        }
        Ok(())
    }

    /// `isDirectoryActionRunning(directory)`
    #[must_use]
    pub fn is_directory_action_running(&self, directory: &str) -> bool {
        let key = self.key_of(directory);
        self.running().contains(&key)
    }

    /// `withDirectoryAction(directory, run)`: one commit or push in a folder at a time.
    ///
    /// # Errors
    /// When one runs there, or `work` fails.
    pub async fn with_directory_action<Answer>(
        &self,
        directory: &str,
        work: impl Future<Output = Result<Answer, GitActionError>>,
    ) -> Result<Answer, GitActionError> {
        let key = self.key_of(directory);
        if !self.running().insert(key.clone()) {
            return Err(refused("A commit or push is already running here"));
        }
        let _running = DirectoryAction { actions: self, key };
        work.await
    }
}
