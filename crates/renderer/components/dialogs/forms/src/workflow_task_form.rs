//! What the form of a planned task starts with.

use kangentic_shared_domain::workflows::default_run_settings;
use kangentic_shared_types::{Number, ProjectBoardSummary, WorkflowTaskRunSettings};

/// The parts of a planned task that its form shows.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkflowTaskInitial {
    pub title: String,
    pub description: String,
    pub labels: Vec<String>,
    pub priority: Number,
    pub project_id: Option<String>,
    pub board_id: Option<String>,
    pub existing_task_id: Option<String>,
    pub run_settings: WorkflowTaskRunSettings,
}

/// How the task runs, or how one runs that nobody changed anything of.
#[must_use]
pub fn run_settings_from(row: Option<&WorkflowTaskRunSettings>) -> WorkflowTaskRunSettings {
    row.cloned().unwrap_or_else(default_run_settings)
}

/// The board of its project that a planned task goes on. Both are `None` while the project has one board, where there
/// is nothing to pick.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskBoard {
    /// The one the form opens on.
    pub opening: Option<String>,
    /// The one that is picked now.
    pub id: Option<String>,
}

impl TaskBoard {
    /// `planned_id` is the board the planned task is read on, while the form is on that task's project.
    #[must_use]
    pub fn of(
        boards: &[ProjectBoardSummary],
        planned_id: Option<&str>,
        picked_id: Option<&str>,
    ) -> Self {
        let opening = opening_board_id(boards, planned_id);
        let picked = boards
            .iter()
            .find(|board| Some(board.id.as_str()) == picked_id);
        let id = match picked.filter(|_| opening.is_some()) {
            Some(board) => Some(board.id.clone()),
            None => opening.clone(),
        };
        Self { opening, id }
    }

    #[must_use]
    pub fn is_changed(&self) -> bool {
        self.id != self.opening
    }
}

/// The planned task's own board, else the home board, where a task goes that names none.
#[must_use]
pub fn opening_board_id(
    boards: &[ProjectBoardSummary],
    planned_id: Option<&str>,
) -> Option<String> {
    if boards.len() < 2 {
        return None;
    }
    let planned = boards
        .iter()
        .find(|board| Some(board.id.as_str()) == planned_id);
    let board = planned.or_else(|| boards.iter().find(|board| board.is_home));
    board
        .or_else(|| boards.first())
        .map(|board| board.id.clone())
}

/// Whether the form has the rows of a planned task. A card that is on a board already has its own.
#[must_use]
pub fn shows_planned_task_rows(is_workflow: bool, initial: Option<&WorkflowTaskInitial>) -> bool {
    let card = initial.and_then(|initial| initial.existing_task_id.as_deref());
    is_workflow && card.is_none_or(str::is_empty)
}
