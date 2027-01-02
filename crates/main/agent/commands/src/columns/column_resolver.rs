//! Which column a name means: `column-resolver.ts`.

use kangentic_database::Stamps;
use kangentic_db_repositories::{BoardRepository, RepositoryError, SwimlaneRepository};
use kangentic_shared_domain::project_boards::board_name_of;
use kangentic_shared_types::{Swimlane, SwimlaneRole};
use rusqlite::Connection;

use crate::board_resolver::BoardsRead;
use crate::error::{CommandError, decline};

#[derive(Debug, Clone)]
pub struct ColumnResolution {
    pub swimlane: Swimlane,
    /// The columns it was chosen from.
    pub all_swimlanes: Vec<Swimlane>,
}

/// Which columns can be meant.
#[derive(Debug, Clone, Copy)]
pub struct ColumnChoice<'a> {
    /// The column meant when no name is given: To Do or Done.
    pub default_role: SwimlaneRole,
    /// Whether the Done column counts although it is archived.
    pub include_archived_done: bool,
    /// Turns the Done column down when it is named, and says what cannot happen there.
    pub refuse_done: Option<&'a str>,
}

/// Every column of the board, Done too.
pub(crate) const ANY_COLUMN: ColumnChoice<'static> = ColumnChoice {
    default_role: SwimlaneRole::Todo,
    include_archived_done: true,
    refuse_done: None,
};

impl Default for ColumnChoice<'_> {
    fn default() -> Self {
        Self {
            default_role: SwimlaneRole::Todo,
            include_archived_done: false,
            refuse_done: None,
        }
    }
}

/// `listActiveSwimlanes`: the columns of every board that are not archived.
pub(crate) fn list_active_swimlanes(
    swimlanes: &SwimlaneRepository<'_>,
) -> Result<Vec<Swimlane>, RepositoryError> {
    Ok(resolvable(swimlanes.list_all()?, false))
}

/// `listBoardColumns`: the columns of every board that are not archived, and Done.
pub(crate) fn list_board_columns(
    swimlanes: &SwimlaneRepository<'_>,
) -> Result<Vec<Swimlane>, RepositoryError> {
    Ok(resolvable(swimlanes.list_all()?, true))
}

pub(crate) fn is_done(swimlane: &Swimlane) -> bool {
    has_role(swimlane, SwimlaneRole::Done)
}

pub(crate) fn role_of(swimlane: &Swimlane) -> Option<SwimlaneRole> {
    swimlane.role.as_ref()?.known()
}

pub(crate) fn has_role(swimlane: &Swimlane, role: SwimlaneRole) -> bool {
    swimlane.role.as_ref().is_some_and(|own| *own == role)
}

pub(crate) fn is_board_column(swimlane: &Swimlane) -> bool {
    !swimlane.is_archived || is_done(swimlane)
}

/// Those of the columns that a name can mean.
pub(crate) fn resolvable(mut columns: Vec<Swimlane>, include_archived_done: bool) -> Vec<Swimlane> {
    columns.retain(|swimlane| {
        if include_archived_done {
            is_board_column(swimlane)
        } else {
            !swimlane.is_archived
        }
    });
    columns
}

/// The column with this name, whatever the case of its letters.
pub(crate) fn column_named<'a>(columns: &'a [Swimlane], name: &str) -> Option<&'a Swimlane> {
    let wanted = name.to_lowercase();
    columns
        .iter()
        .find(|column| column.name.to_lowercase() == wanted)
}

/// Every column with this name. Each board can have one.
pub(crate) fn columns_with_name(columns: &[Swimlane], name: &str) -> Vec<Swimlane> {
    let wanted = name.to_lowercase();
    let named = columns
        .iter()
        .filter(|column| column.name.to_lowercase() == wanted);
    named.cloned().collect()
}

/// `columnsNamed`: every column of this name on the boards a read covers. Done is one too, because `list_columns` lists
/// it.
pub(crate) fn columns_named(
    swimlanes: &SwimlaneRepository<'_>,
    read: &BoardsRead,
    name: &str,
) -> Result<Vec<Swimlane>, CommandError> {
    let mut columns = list_board_columns(swimlanes)?;
    columns.retain(|column| read.covers(&column.id));
    let named = columns_with_name(&columns, name);
    if named.is_empty() {
        return decline(column_not_found(name, &read.labels_of(&columns)));
    }
    Ok(named)
}

fn column_not_found(name: &str, available: &str) -> String {
    format!(
        "Column \"{name}\" not found. Available columns: {available}. (Backlog is not a board column - pass column: \"Backlog\" to create_task to create a backlog item.)"
    )
}

/// The names of the columns, for a refusal.
pub(crate) fn names_of(columns: &[Swimlane]) -> String {
    let names: Vec<&str> = columns.iter().map(|column| column.name.as_str()).collect();
    names.join(", ")
}

/// Which other board has the column, when one does. `columns` are those of every board.
fn other_boards_hint(
    database: &Connection,
    stamps: &dyn Stamps,
    columns: &[Swimlane],
    name: &str,
) -> Result<String, CommandError> {
    let named = columns_with_name(columns, name);
    if named.is_empty() {
        return Ok(String::new());
    }
    let mut boards = BoardRepository::new(database, stamps).list()?;
    boards.retain(|board| named.iter().any(|column| column.board_id == board.id));
    let choices: Vec<String> = boards
        .iter()
        .map(|board| format!("board: \"{}\"", board_name_of(board)))
        .collect();
    Ok(format!(
        " Another board has a column of that name: pass {} for it.",
        choices.join(" or ")
    ))
}

/// The column of one board with this name, or the one of the default role when there is no name. What makes or changes
/// something takes its column from here. A read takes [`columns_named`].
///
/// Two boards can each have a column of the same name. So a caller with a task or a column that exists passes the board
/// it is on, and any other asks `board_to_change`.
///
/// # Errors
/// [`CommandError::Declined`] when there is no such column, or it is the Done column and that is refused.
pub fn resolve_column(
    database: &Connection,
    stamps: &dyn Stamps,
    board_id: &str,
    column_name: Option<&str>,
    choice: ColumnChoice<'_>,
) -> Result<ColumnResolution, CommandError> {
    let column_name = column_name.filter(|name| !name.is_empty());
    let include_done = choice.include_archived_done || choice.refuse_done.is_some();
    let every_boards = SwimlaneRepository::new(database, stamps).list_all()?;
    let (all_swimlanes, others): (Vec<_>, Vec<_>) = resolvable(every_boards, include_done)
        .into_iter()
        .partition(|column| column.board_id == board_id);
    let found = match column_name {
        Some(name) => {
            let Some(matched) = column_named(&all_swimlanes, name) else {
                let hint = other_boards_hint(database, stamps, &others, name)?;
                let refusal = column_not_found(name, &names_of(&all_swimlanes));
                return decline(format!("{refusal}{hint}"));
            };
            Some(matched)
        }
        None => all_swimlanes
            .iter()
            .find(|column| has_role(column, choice.default_role)),
    };
    let Some(swimlane) = found.cloned() else {
        let role = match choice.default_role {
            SwimlaneRole::Todo => "To Do",
            SwimlaneRole::Done => "Done",
        };
        return decline(format!("No {role} column found on this board"));
    };
    if let Some(what_cannot_happen) = choice.refuse_done
        && column_name.is_some()
        && is_done(&swimlane)
    {
        return decline(format!(
            "\"{}\" is the completed column. A task moved there is archived off the board, so {what_cannot_happen}. Put it on the board first, then move it with kangentic_move_task.",
            swimlane.name
        ));
    }
    Ok(ColumnResolution {
        swimlane,
        all_swimlanes,
    })
}
