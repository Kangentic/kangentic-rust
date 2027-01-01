//! Which column a name means: `column-resolver.ts`.

use kangentic_db_repositories::{RepositoryError, SwimlaneRepository};
use kangentic_shared_types::{Swimlane, SwimlaneRole};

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

/// `listActiveSwimlanes`: the columns that are not archived.
///
/// # Errors
/// When the board cannot be read.
pub fn list_active_swimlanes(
    swimlanes: &SwimlaneRepository<'_>,
) -> Result<Vec<Swimlane>, RepositoryError> {
    list_resolvable(swimlanes, false)
}

/// `listBoardColumns`: the columns that are not archived, and Done.
pub(crate) fn list_board_columns(
    swimlanes: &SwimlaneRepository<'_>,
) -> Result<Vec<Swimlane>, RepositoryError> {
    list_resolvable(swimlanes, true)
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

fn list_resolvable(
    swimlanes: &SwimlaneRepository<'_>,
    include_archived_done: bool,
) -> Result<Vec<Swimlane>, RepositoryError> {
    let mut columns = swimlanes.list_home()?;
    columns.retain(|swimlane| {
        if include_archived_done {
            is_board_column(swimlane)
        } else {
            !swimlane.is_archived
        }
    });
    Ok(columns)
}

/// The column with this name, whatever the case of its letters.
pub(crate) fn column_named<'a>(columns: &'a [Swimlane], name: &str) -> Option<&'a Swimlane> {
    let wanted = name.to_lowercase();
    columns
        .iter()
        .find(|column| column.name.to_lowercase() == wanted)
}

/// The names of the columns, for a refusal.
pub(crate) fn names_of(columns: &[Swimlane]) -> String {
    let names: Vec<&str> = columns.iter().map(|column| column.name.as_str()).collect();
    names.join(", ")
}

/// `resolveColumn`: the column with this name, or the one of the default role when there is no name.
///
/// # Errors
/// [`CommandError::Declined`] when there is no such column, or it is the Done column and that is refused.
pub fn resolve_column(
    swimlanes: &SwimlaneRepository<'_>,
    column_name: Option<&str>,
    choice: ColumnChoice<'_>,
) -> Result<ColumnResolution, CommandError> {
    let column_name = column_name.filter(|name| !name.is_empty());
    let include_done = choice.include_archived_done || choice.refuse_done.is_some();
    let all_swimlanes = list_resolvable(swimlanes, include_done)?;
    let found = match column_name {
        Some(name) => {
            let Some(matched) = column_named(&all_swimlanes, name) else {
                return decline(format!(
                    "Column \"{name}\" not found. Available columns: {}. (Backlog is not a board column - pass column: \"Backlog\" to create_task to create a backlog item.)",
                    names_of(&all_swimlanes)
                ));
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
