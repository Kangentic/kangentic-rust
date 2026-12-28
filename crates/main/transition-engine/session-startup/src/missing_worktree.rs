//! A task whose worktree is gone, or belongs to another task by now.

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::files::Files;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_db_repositories::{RepositoryError, TaskRepository};
use kangentic_shared_types::{
    AgentProjectExecutionMode, AppConfig, DEFAULT_AGENT, Swimlane, Task, TaskUpdateInput,
    WorktreeSkipReason,
};
use kangentic_transition_engine::project_rows::ProjectRows;

use super::error::StartupError;
use super::outside::{StartupParts, StartupProject};
use super::task_update::no_change;

/// The worktrees, as far as a start asks for them.
pub trait StartupWorktrees {
    /// `(await backend.worktreeOwnership(cwd, owner)) === 'not-ours'`, on the host the folder is on. No for a folder on
    /// this computer.
    fn is_taken<'a>(
        &'a self,
        cwd: &'a str,
        task: &'a Task,
    ) -> LocalBoxFuture<'a, Result<bool, Caught>>;

    /// `worktreeSkipBeforeBase(..) === null`: nothing keeps the task from getting a worktree of its own.
    fn may_have_worktree<'a>(
        &'a self,
        task: &'a Task,
        project_path: &'a str,
        worktrees_enabled: bool,
    ) -> LocalBoxFuture<'a, bool>;

    /// `readLocalBranchSha`
    fn local_branch_sha<'a>(
        &'a self,
        project_path: &'a str,
        branch_name: &'a str,
    ) -> LocalBoxFuture<'a, Option<String>>;
}

/// `isWorktreeMissing`
#[must_use]
pub fn is_worktree_missing(files: &dyn Files, task: &Task) -> bool {
    worktree_of(task).is_some_and(|worktree| !files.exists(worktree))
}

/// `demoteMissingWorktree`: from now on the task works in the project's folder. It keeps the commit its branch was at.
///
/// # Errors
/// When the task cannot be written.
pub async fn demote_missing_worktree(
    worktrees: &dyn StartupWorktrees,
    rows: &(dyn ProjectRows + 'static),
    task: &Task,
    project_path: &str,
) -> Result<(), RepositoryError> {
    let branch = task
        .branch_name
        .as_deref()
        .filter(|branch| !branch.is_empty());
    let sha = match branch {
        Some(branch) => worktrees.local_branch_sha(project_path, branch).await,
        None => None,
    };
    let update = TaskUpdateInput {
        worktree_path: Some(None),
        branch_name: Some(None),
        resolved_base_branch: Some(None),
        head_sha: sha.filter(|sha| !sha.is_empty()).map(Some),
        ..no_change(&task.id)
    };
    rows.read(|connection, stamps| {
        let tasks = TaskRepository::new(connection, stamps);
        tasks.update(update)?;
        tasks.set_worktree_skip_reason(&task.id, Some(WorktreeSkipReason::WorktreeMissing))
    })
}

impl StartupParts {
    /// [`can_recreate_worktree`]. The original has the answer at once, and here a move or a resume can come in while it
    /// is waited for. `None` says that one did, and then the task is left to it.
    pub(super) async fn can_recreate_unless_changed(
        &self,
        project: &StartupProject,
        task: &Task,
        lane: Option<&Swimlane>,
        config: &AppConfig,
    ) -> Result<Option<bool>, StartupError> {
        let state = || -> Result<_, StartupError> {
            let row = self.rows.read(|connection, stamps| {
                TaskRepository::new(connection, stamps).get_by_id(&task.id)
            })?;
            let row = row.map(|task| (task.swimlane_id, task.session_id, task.worktree_path));
            let has_session = self.sessions.has_session_for_task(&task.id);
            Ok((
                row,
                has_session,
                self.app.is_board_spawn_in_flight(&task.id),
            ))
        };
        let before = state()?;
        let (worktrees, default_agent) =
            (&*self.worktrees, project.defaults.default_agent.as_deref());
        let can =
            can_recreate_worktree(worktrees, task, lane, default_agent, &project.path, config)
                .await;
        Ok((state()? == before).then_some(can))
    }
}

fn worktree_of(task: &Task) -> Option<&str> {
    task.worktree_path
        .as_deref()
        .filter(|path| !path.is_empty())
}

/// `task.worktree_path || projectPath`
pub(super) fn folder_of<'a>(task: &'a Task, project_path: &'a str) -> &'a str {
    worktree_of(task).unwrap_or(project_path)
}

/// Whether Resume can make the task's worktree again. Not for an agent on a server, which works in a folder there.
pub async fn can_recreate_worktree(
    worktrees: &dyn StartupWorktrees,
    task: &Task,
    lane: Option<&Swimlane>,
    project_default_agent: Option<&str>,
    project_path: &str,
    config: &AppConfig,
) -> bool {
    let lane_agent = lane.and_then(|lane| lane.agent_override.as_deref());
    let agent = task.agent_override.as_deref().or(lane_agent);
    let agent = agent.or(project_default_agent).unwrap_or(DEFAULT_AGENT);
    let execution = config.agent.execution.get(agent);
    if execution.is_some_and(|execution| execution.mode == AgentProjectExecutionMode::Remote) {
        return false;
    }
    let is_enabled = config.git.worktrees_enabled;
    worktrees
        .may_have_worktree(task, project_path, is_enabled)
        .await
}
