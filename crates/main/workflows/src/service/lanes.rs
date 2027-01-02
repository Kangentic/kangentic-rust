//! Which columns a task of a workflow runs through (`workflow-lanes.ts` of 0.77.0).
//!
//! [`Workflows::safe_columns`] has those of every board of a project, to look one up by its id. A route, a To Do, a Done
//! or the name of a column belongs to one board, so these are read from the lists here.

use std::cell::RefCell;
use std::collections::HashMap;

use kangentic_db_repositories::BoardRepository;
use kangentic_shared_domain::project_boards::board_name_of;
use kangentic_shared_types::{ProjectBoard, Swimlane, Task, WorkflowDraftTask};
use rusqlite::Connection;

use crate::error::Result;
use crate::service::home::given;
use crate::workflows::Workflows;

/// Where a plan puts a task: on a board, or where the task it takes in is.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct PlannedPlace<'a> {
    pub(crate) board_id: Option<&'a str>,
    pub(crate) existing_task_id: Option<&'a str>,
}

impl<'a> From<&'a WorkflowDraftTask> for PlannedPlace<'a> {
    fn from(planned: &'a WorkflowDraftTask) -> Self {
        Self {
            board_id: given(planned.board_id.as_ref()),
            existing_task_id: given(planned.existing_task_id.as_ref()),
        }
    }
}

/// Keeps the columns of the board that `column_id` is on. All stay when it is not among them.
pub(crate) fn only_board_of(mut columns: Vec<Swimlane>, column_id: &str) -> Vec<Swimlane> {
    let known = columns.iter().find(|column| column.id == column_id);
    if let Some(board_id) = known.map(|column| column.board_id.clone()) {
        columns.retain(|column| column.board_id == board_id);
    }
    columns
}

/// The board that a list of columns of one board is on.
pub(crate) fn board_id_of(columns: &[Swimlane]) -> Option<&str> {
    columns.first().map(|column| column.board_id.as_str())
}

/// `boardNameReader`: the names of boards, where a project has more than one. Reads each project once.
pub(crate) struct BoardNames<'a> {
    workflows: &'a Workflows,
    by_project: RefCell<HashMap<String, Vec<ProjectBoard>>>,
}

impl<'a> BoardNames<'a> {
    pub(crate) fn new(workflows: &'a Workflows) -> Self {
        Self {
            workflows,
            by_project: RefCell::default(),
        }
    }

    /// `None` in a project with one board, where its name means nothing.
    pub(crate) fn name(&self, project_id: &str, board_id: Option<&str>) -> Option<String> {
        if !self.by_project.borrow().contains_key(project_id) {
            let boards = self.workflows.safe_boards(project_id);
            let mut by_project = self.by_project.borrow_mut();
            by_project.insert(project_id.to_owned(), boards);
        }
        let by_project = self.by_project.borrow();
        let boards = by_project.get(project_id)?;
        if boards.len() < 2 {
            return None;
        }
        let board = boards
            .iter()
            .find(|board| Some(board.id.as_str()) == board_id)?;
        Some(board_name_of(board).to_owned())
    }
}

impl Workflows {
    pub(crate) fn boards_in<'a>(&'a self, database: &'a Connection) -> BoardRepository<'a> {
        BoardRepository::new(database, &*self.app.stamps)
    }

    /// `safeLanes`: the columns of every board of a project, or none when they cannot be read.
    pub(crate) fn safe_columns(&self, project_id: &str) -> Vec<Swimlane> {
        self.read_columns(project_id, |database| {
            Ok(self.columns_in(database).list_all()?)
        })
    }

    /// The columns of the board that a column is on.
    pub(crate) fn columns_beside(
        &self,
        database: &Connection,
        column_id: &str,
    ) -> Result<Vec<Swimlane>> {
        let columns = self.columns_in(database).list_all()?;
        Ok(only_board_of(columns, column_id))
    }

    /// `lanesOfTask`: the columns of the board a task is on.
    pub(crate) fn columns_of_task(&self, project_id: &str, task: &Task) -> Vec<Swimlane> {
        only_board_of(self.safe_columns(project_id), &task.swimlane_id)
    }

    /// `lanesOfPlanned`: the columns a planned task will run through. Those of the home board for a plan that names
    /// none, and none for one whose board is gone.
    pub(crate) fn columns_of_planned(
        &self,
        project_id: &str,
        planned: PlannedPlace<'_>,
    ) -> Vec<Swimlane> {
        self.read_columns(project_id, |database| {
            let columns = self.columns_in(database);
            let existing = planned
                .existing_task_id
                .and_then(|task_id| self.taken_in_task(database, task_id));
            // An empty name is none, as in the original.
            let board_id = planned.board_id.filter(|id| !id.is_empty());
            Ok(match (existing, board_id) {
                (Some(existing), _) => only_board_of(columns.list_all()?, &existing.swimlane_id),
                (None, Some(board_id)) => columns.list_for_board(board_id)?,
                (None, None) => columns.list_home()?,
            })
        })
    }

    /// The task a plan takes in. One that cannot be read counts as gone, which leaves the home board's columns.
    fn taken_in_task(&self, database: &Connection, task_id: &str) -> Option<Task> {
        let task = self.tasks_in(database).get_by_id(task_id);
        task.unwrap_or_else(|error| {
            self.report(&error.into(), "take_in_read");
            None
        })
    }

    fn read_columns(
        &self,
        project_id: &str,
        columns: impl Fn(&Connection) -> Result<Vec<Swimlane>>,
    ) -> Vec<Swimlane> {
        let read = || match self.existing_database(project_id)? {
            Some(database) => columns(&database),
            None => Ok(Vec::new()),
        };
        read().unwrap_or_else(|error| {
            self.report(&error, "lanes_read");
            Vec::new()
        })
    }

    /// None when they cannot be read. A task is then named without its board, as in a project with one.
    fn safe_boards(&self, project_id: &str) -> Vec<ProjectBoard> {
        let read = || -> Result<Vec<ProjectBoard>> {
            match self.existing_database(project_id)? {
                Some(database) => Ok(self.boards_in(&database).list()?),
                None => Ok(Vec::new()),
            }
        };
        read().unwrap_or_else(|error| {
            self.report(&error, "boards_read");
            Vec::new()
        })
    }
}
