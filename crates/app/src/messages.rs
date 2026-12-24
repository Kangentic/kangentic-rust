//! What the page and the core of this first app say to each other. Both programs of this crate use it.
//!
//! The five task messages have the names and fields the rest of the port uses, so `join-board` can move them
//! to the crate that sends them. The board as one state, the terminal and the two about the core are this
//! app's own.

use kangentic_core_link::{Request, TerminalId, Topic};
use kangentic_shared_types::{
    Project, Swimlane, SwimlaneRole, Task, TaskCreateInput, TaskMoveInput, TaskUnarchiveInput,
    TaskUpdateInput, ipc,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateTask {
    pub input: TaskCreateInput,
    pub project_id: Option<String>,
}

#[cfg(any(target_family = "wasm", test))]
impl CreateTask {
    /// With every other setting left out, as the original's dialog leaves out what nobody set.
    pub fn new(
        title: &str,
        description: &str,
        column: &str,
        project_id: Option<String>,
    ) -> serde_json::Result<Self> {
        let given = serde_json::json!({
            "title": title, "description": description, "swimlane_id": column,
        });
        let input = serde_json::from_value(given)?;
        Ok(Self { input, project_id })
    }
}

impl Request for CreateTask {
    const NAME: &'static str = ipc::TASK_CREATE;
    type Answer = Task;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateTask {
    pub input: TaskUpdateInput,
    pub project_id: Option<String>,
}

#[cfg(target_family = "wasm")]
impl UpdateTask {
    /// Changes these two and nothing else.
    pub fn new(
        id: &str,
        title: &str,
        description: &str,
        project_id: Option<String>,
    ) -> serde_json::Result<Self> {
        let given = serde_json::json!({ "id": id, "title": title, "description": description });
        let input = serde_json::from_value(given)?;
        Ok(Self { input, project_id })
    }
}

impl Request for UpdateTask {
    const NAME: &'static str = ipc::TASK_UPDATE;
    type Answer = Task;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteTask {
    pub id: String,
    pub project_id: Option<String>,
}

impl Request for DeleteTask {
    const NAME: &'static str = ipc::TASK_DELETE;
    type Answer = ();
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveTask {
    pub input: TaskMoveInput,
    pub project_id: Option<String>,
}

impl Request for MoveTask {
    const NAME: &'static str = ipc::TASK_MOVE;
    type Answer = ();
}

/// Takes a task out of Done.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnarchiveTask {
    pub input: TaskUnarchiveInput,
    pub project_id: Option<String>,
}

impl Request for UnarchiveTask {
    const NAME: &'static str = ipc::TASK_UNARCHIVE;
    type Answer = Option<Task>;
}

/// The open project's columns and tasks.
pub struct Board;

impl Topic for Board {
    const NAME: &'static str = "firstApp.board";
    type State = BoardState;
    type Change = BoardChange;
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardState {
    /// `None` when none could be opened, and then `trouble` says why.
    pub project: Option<Project>,
    pub columns: Vec<Swimlane>,
    /// The finished ones too, which have an `archived_at`.
    pub tasks: Vec<Task>,
    pub trouble: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BoardChange {
    /// New tasks, and tasks that are different now. One move changes its neighbours' positions too, so they
    /// come together.
    Saved(Vec<Task>),
    Deleted(String),
}

impl BoardState {
    pub fn apply(&mut self, change: BoardChange) {
        match change {
            BoardChange::Saved(saved) => {
                for task in saved {
                    match self.tasks.iter_mut().find(|known| known.id == task.id) {
                        Some(known) => *known = task,
                        None => self.tasks.push(task),
                    }
                }
            }
            BoardChange::Deleted(id) => self.tasks.retain(|task| task.id != id),
        }
    }
}

pub fn is_done(column: &Swimlane) -> bool {
    column.role.as_ref().and_then(|role| role.known()) == Some(SwimlaneRole::Done)
}

/// The terminal of one task. The core starts its recording the first time somebody asks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenTerminalOf {
    pub task_id: String,
}

impl Request for OpenTerminalOf {
    const NAME: &'static str = "firstApp.openTerminal";
    type Answer = TaskTerminal;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskTerminal {
    pub terminal: TerminalId,
    pub columns: usize,
    pub rows: usize,
}

/// Which build of this program the core is. A window of another build starts it again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskBuild {}

impl Request for AskBuild {
    const NAME: &'static str = "firstApp.build";
    type Answer = String;
}

/// Asks the core to end by itself, once what it is writing is written. No page asks for that.
#[cfg(not(target_family = "wasm"))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StopCore {}

#[cfg(not(target_family = "wasm"))]
impl Request for StopCore {
    const NAME: &'static str = "firstApp.stop";
    type Answer = ();
}
