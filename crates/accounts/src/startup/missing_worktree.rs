//! A task whose worktree is gone, or belongs to another task by now.

use futures_util::future::LocalBoxFuture;
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_shared_types::{AgentProjectExecutionMode, AppConfig, DEFAULT_AGENT, Swimlane, Task};

/// The worktrees, as far as a start asks for them.
pub trait StartupWorktrees {
    /// `(await backend.worktreeOwnership(cwd, owner)) === 'not-ours'`, on the host the folder is on. No for a folder on
    /// this computer.
    fn is_taken<'a>(&'a self, cwd: &'a str, task: &'a Task) -> LocalBoxFuture<'a, Result<bool, Caught>>;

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
    worktrees.may_have_worktree(task, project_path, is_enabled).await
}
