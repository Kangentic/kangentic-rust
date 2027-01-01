//! What the engine asks of the rest of the app, and the plain data that its pure core plans with. Like
//! [`crate::app`], one trait for each part.

use std::collections::HashSet;

use futures_util::future::LocalBoxFuture;
use kangentic_db_repositories::CappedColumnTask;
use kangentic_shared_types::{
    Number, OrUnknown, Swimlane, Task, WorkflowReopenedTask, WorkflowState,
};

use crate::error::Result;

/// A task and the project it is on: `inFlightKey` of the original.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[cfg_attr(
    test,
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "camelCase")
)]
pub struct TaskKey {
    pub project_id: String,
    pub task_id: String,
}

/// `CorePlace`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    test,
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "camelCase")
)]
pub enum CorePlace {
    Todo,
    Working,
    Done,
}

/// `CoreTask`
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(
    test,
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "camelCase")
)]
pub struct CoreTask {
    pub project_id: String,
    pub task_id: String,
    pub display_id: Number,
    pub place: CorePlace,
    /// Its order in To Do. The first one starts first.
    pub todo_position: Number,
    /// The column a start moves it to. `None` when its board has none.
    pub start_column_id: Option<String>,
    /// That column starts an agent.
    pub start_takes_slot: bool,
    /// When it last came to Done.
    pub archived_at: Option<String>,
}

/// `CoreLink`
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(
    test,
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "camelCase")
)]
pub struct CoreLink {
    pub blocker_project_id: String,
    pub blocker_task_id: String,
    pub blocked_project_id: String,
    pub blocked_task_id: String,
}

/// `CoreWorkflow`: one workflow that runs or is paused.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(
    test,
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "camelCase")
)]
pub struct CoreWorkflow {
    pub workflow_id: String,
    pub home_project_id: String,
    pub state: OrUnknown<WorkflowState>,
    pub started_at: Option<String>,
    pub tasks: Vec<CoreTask>,
    pub links: Vec<CoreLink>,
    /// The links with an end that no longer exists. They hold no task back.
    pub gone_links: Vec<CoreLink>,
    /// The tasks that a workflow paused by a reopen waits for.
    pub reopened_tasks: Option<Vec<WorkflowReopenedTask>>,
}

/// The move that starts a task.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(
    test,
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "camelCase")
)]
pub struct StartIntent {
    pub workflow_id: String,
    pub home_project_id: String,
    pub project_id: String,
    pub task_id: String,
    pub to_swimlane_id: String,
    pub takes_slot: bool,
}

/// `CoreIntent`: one thing for the engine to do.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(
    test,
    derive(serde::Serialize, serde::Deserialize),
    serde(
        tag = "kind",
        rename_all = "kebab-case",
        rename_all_fields = "camelCase"
    )
)]
pub enum CoreIntent {
    Start(StartIntent),
    Complete {
        workflow_id: String,
        home_project_id: String,
    },
    DropLinks {
        workflow_id: String,
        home_project_id: String,
        links: Vec<CoreLink>,
    },
    /// Every reopened task is done again. `task_ids` are those still in the workflow, and `waited_on` is all that
    /// it waited for.
    ResumeReopened {
        workflow_id: String,
        home_project_id: String,
        task_ids: Vec<String>,
        waited_on: Vec<WorkflowReopenedTask>,
    },
}

/// How many more agents can start in a column of a project. Infinite when it has no limit.
pub type ColumnRoom<'a> = dyn FnMut(&str, &str) -> Result<f64> + 'a;

/// What [`EngineCore::plan_pass`] plans with.
#[derive(Debug, Clone, Copy)]
pub struct PassInput<'a> {
    pub workflows: &'a [CoreWorkflow],
    /// Below zero when the starts under way take more than there are.
    pub free_slots: f64,
    /// The tasks that are not to start in this pass: their start is under way, or waits for its next try.
    pub in_flight: &'a HashSet<TaskKey>,
}

/// The pure core of the engine, which decides: `src/main/workflows/engine/workflow-engine-core.ts`.
pub trait EngineCore {
    /// `wouldCreateCycle`. `links` are pairs of a blocker and the task that waits for it.
    fn would_create_cycle(
        &self,
        links: &[(&str, &str)],
        blocker_id: &str,
        blocked_id: &str,
    ) -> bool;

    /// `planPass`
    ///
    /// # Errors
    /// Only what `room` failed with.
    fn plan_pass(&self, input: PassInput<'_>, room: &mut ColumnRoom<'_>)
    -> Result<Vec<CoreIntent>>;
}

/// `src/main/transition-engine/column-capacity.ts`
pub trait ColumnLimits {
    /// `columnRoom`: the column's limit without the tasks in it that have a slot or wait for one.
    fn room(
        &self,
        column: &Swimlane,
        capped: &[CappedColumnTask],
        claimed_task_ids: &HashSet<String>,
    ) -> f64;
}

pub trait Fetches {
    /// `forgetRecentFetches`: the next worktree of the project fetches its base branch again.
    fn forget_recent(&self, project_path: &str);
}

/// What goes with the start of a workflow's task.
pub trait TaskStarts {
    /// `notifySpawnBlocked` with the step and the cause that `spawnFailureOf` reads from the error, and the
    /// start path `workflow`.
    ///
    /// # Errors
    /// When it cannot be shown.
    fn start_blocked(
        &self,
        project_id: &str,
        task: &Task,
        error: &crate::WorkflowError,
    ) -> Result<()>;
}

/// The thread that the workflows run on.
pub trait EventLoop {
    /// `setImmediate`: ready once everything else that is due has had its turn.
    fn next_turn(&self) -> LocalBoxFuture<'static, ()>;

    /// `performance.now()`
    fn precise_ms(&self) -> f64;
}
