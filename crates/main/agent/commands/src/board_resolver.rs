//! Which boards of a project a command reads, beside [`column_resolver`](crate::columns::column_resolver), which finds a
//! column on them (`board-resolver.ts` of 0.77.0).
//!
//! A board's name means nothing in a project with one board, so nothing is labelled there, and every answer stays what it
//! was.

use std::collections::HashMap;

use kangentic_db_repositories::BoardRepository;
use kangentic_project_boards::{
    BoardElsewhere, NamedBoard, boards_elsewhere_hint, find_boards_named, named_boards,
};
use kangentic_shared_domain::js::trim;
use kangentic_shared_domain::project_boards::{board_name_of, board_with_name};
use kangentic_shared_types::{Project, ProjectBoard, Swimlane};
use kangentic_workflows::WorkflowError;
use serde_json::Value;

use crate::context::CommandContext;
use crate::error::{CommandError, Result, decline};
use crate::params::Params;

/// The boards a read covers: the one named, or every board of the project.
pub(crate) struct BoardsRead {
    boards: Vec<ProjectBoard>,
    /// Whether the project has more than one board, whatever this read covers.
    several: bool,
    /// The name of the board of each column that is covered. Empty in a project with one board.
    board_names: HashMap<String, String>,
}

impl BoardsRead {
    /// The caller named one of several boards, so this read leaves the others out.
    pub(crate) fn is_one_of_several(&self) -> bool {
        self.several && self.boards.len() == 1
    }

    /// False only for a column of a board the caller left out.
    pub(crate) fn covers(&self, column_id: &str) -> bool {
        !self.several || self.board_names.contains_key(column_id)
    }

    /// The board's name when the read covers several, for a line that would be ambiguous without it.
    pub(crate) fn board_name(&self, column_id: &str) -> Option<&str> {
        let name = self.board_names.get(column_id)?;
        (self.boards.len() > 1).then_some(name)
    }

    /// "Bugfix > Review" when the read covers several boards, else the column's name alone.
    pub(crate) fn column_label(&self, column_id: &str, column_name: &str) -> String {
        self.board_name(column_id).map_or_else(
            || column_name.to_owned(),
            |board| format!("{board} > {column_name}"),
        )
    }

    /// The labels of these columns, for a refusal.
    pub(crate) fn labels_of<'a>(&self, columns: impl IntoIterator<Item = &'a Swimlane>) -> String {
        let labels: Vec<String> = columns
            .into_iter()
            .map(|column| self.column_label(&column.id, &column.name))
            .collect();
        labels.join(", ")
    }

    /// The columns of the read, each board's together, in the order the boards are in.
    pub(crate) fn by_board(&self, mut columns: Vec<Swimlane>) -> Vec<Vec<Swimlane>> {
        columns.retain(|column| self.covers(&column.id));
        if self.boards.len() == 1 {
            return vec![columns];
        }
        let on = |board: &ProjectBoard| {
            let own = columns.iter().filter(|column| column.board_id == board.id);
            own.cloned().collect()
        };
        self.boards.iter().map(on).collect()
    }

    /// The board whose completed tasks a Done column counts. `None` for all of them, in a project with one board.
    pub(crate) fn board_of_done<'a>(&self, done: &'a Swimlane) -> Option<&'a str> {
        self.several.then_some(done.board_id.as_str())
    }
}

/// The boards this command reads: the one its argument `board` has the name or the id of, else all of them.
///
/// It takes the project's database for itself and lets go of it, because a name that fits none is looked for in the other
/// projects, and nobody holds two databases at once.
pub(crate) fn boards_to_read(params: Params<'_>, context: &CommandContext) -> Result<BoardsRead> {
    boards_named(params.value("board"), context)
}

/// Every board of the project.
pub(crate) fn every_board(context: &CommandContext) -> Result<BoardsRead> {
    boards_named(None, context)
}

fn boards_named(requested: Option<&Value>, context: &CommandContext) -> Result<BoardsRead> {
    let (mut boards, columns) = {
        let database = context.database()?;
        let boards = BoardRepository::new(&database, &*context.app.stamps).list()?;
        let columns = if boards.len() > 1 {
            context.swimlanes(&database).list_all()?
        } else {
            Vec::new()
        };
        (boards, columns)
    };
    let several = boards.len() > 1;
    if let Some(named) = named_board(&boards, requested, context)? {
        boards = vec![named];
    }
    let mut board_names = HashMap::new();
    for column in columns {
        if let Some(board) = boards.iter().find(|board| board.id == column.board_id) {
            board_names.insert(column.id, board_name_of(board).to_owned());
        }
    }
    Ok(BoardsRead {
        boards,
        several,
        board_names,
    })
}

/// What a command that writes to one board knows of its call.
pub struct BoardAsked<'a> {
    /// The project it writes to. Another one than the caller's own for a task planned there.
    pub project_id: &'a str,
    /// The argument `board`.
    pub board: Option<&'a Value>,
    /// The caller's task when the call names no project. It stands for the board it is on.
    pub own_task_id: Option<&'a str>,
    /// A sentence that says what did not happen, for a refusal.
    pub consequence: &'a str,
}

/// The one board a write goes to. `None` when the project has no database.
///
/// Several boards and none named is a refusal, never a guess: nothing tells which one the user has in mind, and the
/// board on the screen may be another. A phone shows the home board, so there it means that one.
///
/// # Errors
/// When the name fits no board, several boards are there and none is named, or the database fails.
pub fn require_board(
    asked: &BoardAsked<'_>,
    context: &CommandContext,
) -> Result<Option<ProjectBoard>> {
    let consequence = asked.consequence;
    let (mut boards, own_board) = {
        let Some(database) = context.app.databases.existing(asked.project_id)? else {
            return Ok(None);
        };
        let boards = BoardRepository::new(&database, &*context.app.stamps).list()?;
        let own_task = match asked.own_task_id {
            Some(task_id) if boards.len() > 1 => context.tasks(&database).get_by_id(task_id)?,
            _ => None,
        };
        let own_board = match own_task {
            Some(task) => {
                let columns = context.swimlanes(&database).list_all()?;
                let mut columns = columns.into_iter();
                let column = columns.find(|column| column.id == task.swimlane_id);
                // One whose column is gone counts for the home board.
                let home = || boards.iter().find(|board| board.is_home);
                column
                    .map(|column| column.board_id)
                    .or_else(|| home().map(|board| board.id.clone()))
            }
            None => None,
        };
        (boards, own_board)
    };
    let named = named_board(&boards, asked.board, context).map_err(|error| match error {
        CommandError::Declined(refusal) => {
            CommandError::declined(format!("{refusal} {consequence}"))
        }
        other => other,
    })?;
    if named.is_some() {
        return Ok(named);
    }
    if boards.len() == 1 || context.caller.is_phone {
        return Ok(Some(boards.swap_remove(0)));
    }
    let own = boards
        .iter()
        .find(|board| Some(&board.id) == own_board.as_ref());
    if let Some(own) = own {
        return Ok(Some(own.clone()));
    }
    decline(format!(
        "This project has several boards: {}. Pass `board` with the one the user means, or ask them which. {consequence}",
        quoted_names(&boards)
    ))
}

fn quoted_names(boards: &[ProjectBoard]) -> String {
    let names: Vec<String> = boards
        .iter()
        .map(|board| format!("\"{}\"", board_name_of(board)))
        .collect();
    names.join(", ")
}

/// The board the caller asked for, or `None` when it named none.
fn named_board(
    boards: &[ProjectBoard],
    requested: Option<&Value>,
    context: &CommandContext,
) -> Result<Option<ProjectBoard>> {
    let Some(requested) = requested else {
        return Ok(None);
    };
    // A phone passes arguments that no schema has checked.
    let Some(name) = requested.as_str().map(trim) else {
        return decline("board must be the name or id of a board.");
    };
    if name.is_empty() {
        return Ok(None);
    }
    let by_id = boards.iter().find(|board| board.id == name);
    if let Some(board) = by_id.or_else(|| board_with_name(boards, name, None)) {
        return Ok(Some(board.clone()));
    }
    let elsewhere = boards_elsewhere(name, context)?;
    if !elsewhere.is_empty() {
        return decline(format!(
            "This project has no board named \"{name}\". {}",
            boards_elsewhere_hint(&elsewhere)
        ));
    }
    if boards.len() == 1 {
        return decline(format!(
            "No board named \"{name}\". This project has one board, so leave `board` out."
        ));
    }
    decline(format!(
        "No board named \"{name}\". This project's boards: {}.",
        quoted_names(boards)
    ))
}

/// The boards of this name in the other projects.
fn boards_elsewhere(name: &str, context: &CommandContext) -> Result<Vec<BoardElsewhere>> {
    let projects = (context.app.projects)()?;
    let boards_of = |project: &Project| {
        boards_of_project(&project.id, context).unwrap_or_else(|error| {
            // The answer only leaves out one project's boards.
            let reports = &context.app.reports;
            reports.report(&error, "list_boards", None, true);
            Vec::new()
        })
    };
    let own = Some(context.project_id.as_str());
    Ok(find_boards_named(&projects, name, own, boards_of))
}

/// A project nobody opened is read without opening it.
fn boards_of_project(project_id: &str, context: &CommandContext) -> Result<Vec<NamedBoard>> {
    let databases = &context.app.databases;
    if let Some(database) = databases.open(project_id) {
        return Ok(named_boards(&database)?);
    }
    let mut boards = Vec::new();
    databases.peek(project_id, &mut |connection| {
        boards =
            named_boards(connection).map_err(|error| WorkflowError::Repository(error.into()))?;
        Ok(())
    })?;
    Ok(boards)
}
