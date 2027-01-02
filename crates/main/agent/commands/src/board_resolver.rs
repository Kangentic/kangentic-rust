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
use kangentic_shared_types::{Project, ProjectBoard, Swimlane, Task};
use kangentic_workflows::WorkflowError;
use kangentic_workflows::app::Database;
use rusqlite::Connection;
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
    if let Some(named) = named_board(&boards, requested, context).map_err(NotNamed::told)? {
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
    let Some(database) = context.app.databases.existing(asked.project_id)? else {
        return Ok(None);
    };
    let told = |error: NotNamed| with_consequence(error.told(), asked.consequence);
    Ok(Some(one_board(database, asked, context, told)?.board))
}

/// The board of a write, and what its answer says of it.
pub(crate) struct OnBoard {
    pub(crate) board: ProjectBoard,
    /// Whether the project has more than one.
    several: bool,
}

impl OnBoard {
    /// The board's name, when the project has several.
    pub(crate) fn name(&self) -> Option<&str> {
        self.several.then(|| board_name_of(&self.board))
    }

    /// What an answer adds after the name of a column.
    pub(crate) fn note(&self) -> String {
        let name = self.name();
        name.map_or_else(String::new, |name| format!(" on the \"{name}\" board"))
    }
}

/// The one board of the command's own project that it changes. It takes the database for itself, as [`boards_to_read`].
pub(crate) fn board_to_change(
    board: Option<&Value>,
    context: &CommandContext,
    consequence: &str,
) -> Result<OnBoard> {
    let told = |error: NotNamed| with_consequence(error.told(), consequence);
    own_board(board, context, consequence, told)
}

/// The same for a task that goes to another board. A board that only other projects have takes another tool.
pub(crate) fn board_to_move_to(board: &Value, context: &CommandContext) -> Result<OnBoard> {
    const CONSEQUENCE: &str = "The task did not move.";
    own_board(Some(board), context, CONSEQUENCE, |error| match error {
        NotNamed::Elsewhere(_, boards) => CommandError::declined(format!(
            "{CONSEQUENCE} {}",
            board_of_another_project(&boards)
        )),
        other => with_consequence(other.told(), CONSEQUENCE),
    })
}

fn own_board(
    board: Option<&Value>,
    context: &CommandContext,
    consequence: &str,
    told: impl FnOnce(NotNamed) -> CommandError,
) -> Result<OnBoard> {
    let asked = BoardAsked {
        project_id: &context.project_id,
        board,
        own_task_id: context.caller.own_board_task_id.as_deref(),
        consequence,
    };
    one_board(context.database()?, &asked, context, told)
}

/// What to call instead, for a move to a board that only other projects have.
fn board_of_another_project(boards: &[BoardElsewhere]) -> String {
    let is_name_enough = matches!(boards, [only] if !only.is_project_name_shared);
    let calls: Vec<String> = boards
        .iter()
        .map(|board| {
            let (name, id, on) = (&board.project_name, &board.project_id, &board.board_name);
            if is_name_enough {
                format!("targetProject: \"{name}\" and board: \"{on}\"")
            } else {
                format!("targetProject: \"{id}\" and board: \"{on}\" ({name})")
            }
        })
        .collect();
    format!(
        "This project has no board of that name. To move it to another project, use kangentic_move_task_to_project with {}.",
        calls.join(", or ")
    )
}

/// The board an existing task is on, and the home board for a task whose column is gone.
pub(crate) fn board_id_of_task(
    task: &Task,
    context: &CommandContext,
    database: &Connection,
) -> Result<String> {
    let column = context.swimlanes(database).get_by_id(&task.swimlane_id)?;
    Ok(match column {
        Some(column) => column.board_id,
        None => {
            BoardRepository::new(database, &*context.app.stamps)
                .home()?
                .id
        }
    })
}

fn with_consequence(error: CommandError, consequence: &str) -> CommandError {
    match error {
        CommandError::Declined(refusal) => {
            CommandError::declined(format!("{refusal} {consequence}"))
        }
        other => other,
    }
}

fn one_board(
    database: Database,
    asked: &BoardAsked<'_>,
    context: &CommandContext,
    told: impl FnOnce(NotNamed) -> CommandError,
) -> Result<OnBoard> {
    let mut boards = BoardRepository::new(&database, &*context.app.stamps).list()?;
    let several = boards.len() > 1;
    let own_task = match asked.own_task_id {
        Some(task_id) if several => context.tasks(&database).get_by_id(task_id)?,
        _ => None,
    };
    let own_board = match &own_task {
        Some(task) => Some(board_id_of_task(task, context, &database)?),
        None => None,
    };
    drop(database);
    if let Some(board) = named_board(&boards, asked.board, context).map_err(told)? {
        return Ok(OnBoard { board, several });
    }
    let meant = if several && !context.caller.is_phone {
        let mut boards = boards.iter();
        boards.position(|board| Some(&board.id) == own_board.as_ref())
    } else {
        Some(0)
    };
    match meant {
        Some(place) => Ok(OnBoard {
            board: boards.swap_remove(place),
            several,
        }),
        None => decline(format!(
            "This project has several boards: {}. Pass `board` with the one the user means, or ask them which. {}",
            quoted_names(&boards),
            asked.consequence
        )),
    }
}

/// Why a board was not found.
enum NotNamed {
    /// Only other projects have one of this name.
    Elsewhere(String, Vec<BoardElsewhere>),
    Other(CommandError),
}

impl NotNamed {
    fn told(self) -> CommandError {
        match self {
            Self::Elsewhere(name, boards) => CommandError::declined(format!(
                "This project has no board named \"{name}\". {}",
                boards_elsewhere_hint(&boards)
            )),
            Self::Other(error) => error,
        }
    }
}

impl From<CommandError> for NotNamed {
    fn from(error: CommandError) -> Self {
        Self::Other(error)
    }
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
) -> std::result::Result<Option<ProjectBoard>, NotNamed> {
    let refused = |refusal: String| Err(CommandError::declined(refusal).into());
    let Some(requested) = requested else {
        return Ok(None);
    };
    // A phone passes arguments that no schema has checked.
    let Some(name) = requested.as_str().map(trim) else {
        return refused("board must be the name or id of a board.".to_owned());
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
        return Err(NotNamed::Elsewhere(name.to_owned(), elsewhere));
    }
    if boards.len() == 1 {
        return refused(format!(
            "No board named \"{name}\". This project has one board, so leave `board` out."
        ));
    }
    refused(format!(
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
