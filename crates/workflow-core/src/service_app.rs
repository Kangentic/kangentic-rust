//! What the service asks of the rest of the app, when it plans, starts, pauses and changes a workflow. Like
//! [`crate::app`], one trait for each part.

use std::any::Any;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_db_repositories::TaskRepository;
use kangentic_shared_types::{BoardProfile, Session, SuspendedBy, Task};
use rusqlite::Connection;

use crate::error::Result;

/// The pure core of the engine: `src/main/workflows/engine/workflow-engine-core.ts`.
pub trait EngineCore {
    /// `wouldCreateCycle`. `links` are pairs of a blocker and the task that waits for it.
    fn would_create_cycle(&self, links: &[(&str, &str)], blocker_id: &str, blocked_id: &str) -> bool;
}

/// How an agent's tools name a task and a profile: `src/main/agent/commands/`.
pub trait Selectors {
    /// `resolveTask`: by its number or its id.
    ///
    /// # Errors
    /// When the board cannot be read.
    fn task(&self, tasks: &TaskRepository<'_>, selector: &str) -> Result<Option<Task>>;

    /// `findProfile`: by its id or its name.
    fn profile<'a>(&self, profiles: &'a [BoardProfile], selector: &str) -> Option<&'a BoardProfile>;
}

/// The agent, model and effort a planned task asks for, and what else decides its agent:
/// `SpawnOverrideValidationInput`.
#[derive(Debug, Clone, Copy)]
pub struct PlannedOverrides<'a> {
    pub agent: Option<&'a str>,
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    /// The agent of the To Do column.
    pub column_agent: Option<&'a str>,
    pub project_agent: Option<&'a str>,
    pub cli_paths: &'a IndexMap<String, Option<String>>,
    pub discovered_models: &'a IndexMap<String, Vec<String>>,
}

/// The agents a planned task can run: `agentRegistry` and `spawn-override-validation.ts`.
pub trait PlannedAgents {
    /// `agentRegistry.has`
    fn is_registered(&self, agent: &str) -> bool;

    /// `agentRegistry.list`
    fn names(&self) -> Vec<String>;

    /// `validateSpawnOverrides`: why the agent does not take the model or the effort.
    fn rejection<'a>(&'a self, overrides: PlannedOverrides<'a>) -> LocalBoxFuture<'a, Option<String>>;
}

/// `PauseTaskSessionOutcome`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PauseOutcome {
    Paused,
    NotLive,
    /// The task runs another session than the one to pause.
    Declined,
}

/// Something that is held until this is dropped.
pub type Held = Box<dyn Any>;

/// Pauses and brings back the agents of tasks: `src/main/ipc/handlers/` and `agent-spawn.ts`.
pub trait TaskAgents {
    /// `pauseTaskSession`. With `only_session_id`, only while the task runs that session (`stillEligible`).
    fn pause<'a>(
        &'a self,
        project_id: &'a str,
        task_id: &'a str,
        only_session_id: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Result<PauseOutcome>>;

    /// `resumeTaskSession`: `None` when it was not resumed after all. A start that fails is shown to the user
    /// too: its `onFailed` is `notifySpawnBlocked` with the start path `workflow`.
    fn resume<'a>(
        &'a self,
        project_id: &'a str,
        task_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<Session>>>;

    /// `autoSpawnForTask` with the start path `workflow`.
    fn start(&self, project_id: &str, task: &Task, swimlane_id: &str) -> LocalBoxFuture<'static, Result<()>>;

    /// `reconcileTaskSessionRef`: the task as it is now, and its live session.
    ///
    /// # Errors
    /// When there is no such task, or its project cannot be read.
    fn reconcile(&self, project_id: &str, task_id: &str) -> Result<(Task, Option<Session>)>;

    /// `withTaskLock`: nothing else changes the task's session while the answer is held.
    fn lock<'a>(&'a self, task_id: &'a str) -> LocalBoxFuture<'a, Held>;

    /// `isHeldPauseSource`: a pause by this one stays until the user resumes it.
    fn is_held_pause(&self, suspended_by: SuspendedBy) -> bool;

    /// `markOwnCallSession`: the session's own call takes effect while the answer is held.
    fn mark_own_call(&self, session_id: &str) -> Held;

    /// `waitForOwnAgentTurn`: until the turn in which the session made the call is over. `call` says what it
    /// did, for the log.
    fn wait_for_own_turn<'a>(&'a self, session_id: &'a str, call: &'a str) -> LocalBoxFuture<'a, Result<()>>;
}

/// Deletes tasks: `src/main/ipc/helpers/task-delete.ts` and `TaskRepository.delete`.
pub trait TaskRemovals {
    /// `deleteTaskWithCleanup`: with its agent, its worktree and its files. Answers no for a task that `only_if`
    /// refuses once the task is locked.
    fn delete<'a>(
        &'a self,
        project_id: &'a str,
        project_path: Option<&'a str>,
        task_id: &'a str,
        only_if: &'a dyn Fn(&Task) -> bool,
    ) -> LocalBoxFuture<'a, Result<bool>>;

    /// `TaskRepository.delete`, for a task that was just made and has nothing but its row. That includes its
    /// links, and the dev ports that the app's own database keeps for it.
    ///
    /// # Errors
    /// When the row cannot be deleted.
    fn delete_row(&self, database: &Connection, task_id: &str) -> Result<()>;
}
