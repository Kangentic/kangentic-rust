//! `move-target.ts`: the column that a row, or an agent, moves a task to.

use std::cmp::Ordering;

use kangentic_db_repositories::column_name_key;
use kangentic_shared_domain::js;
use kangentic_shared_domain::project_boards::board_of_column;
use kangentic_shared_domain::workflows::{Route, is_forward_of, is_on_route, next_on_route};
use kangentic_shared_types::{Swimlane, SwimlaneRole, Task};

/// Done is stored as archived.
fn is_on_board(column: &Swimlane) -> bool {
    let is_done = column
        .role
        .as_ref()
        .is_some_and(|role| *role == SwimlaneRole::Done);
    (!column.is_archived || is_done) && !column.is_ghost
}

/// The column `requested` names, where `None` and `next` are the one after `from_column_id`. A step forward
/// that is not on the task's `route` becomes the next one that is. `project_columns` may be those of every board, and
/// the answer is on the board of `from_column_id`.
///
/// # Errors
/// Why there is no such column, for the log of runs.
pub fn resolve_move_target(
    project_columns: &[Swimlane],
    from_column_id: &str,
    requested: Option<&str>,
    route: Option<Route<'_>>,
) -> Result<Swimlane, String> {
    let columns = board_of_column(project_columns, Some(from_column_id));
    target_on_board(&columns, from_column_id, requested, route).cloned()
}

fn target_on_board<'a>(
    columns: &'a [Swimlane],
    from_column_id: &str,
    requested: Option<&str>,
    route: Option<Route<'_>>,
) -> Result<&'a Swimlane, String> {
    let mut board: Vec<&Swimlane> = columns
        .iter()
        .filter(|column| is_on_board(column))
        .collect();
    board.sort_by(|left, right| {
        left.position
            .partial_cmp(&right.position)
            .unwrap_or(Ordering::Equal)
    });
    let from = columns.iter().find(|column| column.id == from_column_id);

    let wanted = requested.map(column_name_key);
    let (Some(requested), Some(wanted)) = (requested, wanted.filter(|wanted| wanted != "next"))
    else {
        let from = from.ok_or("The task is in a column that no longer exists.")?;
        return match route {
            Some(route) => next_on_route(columns, route, &from.id).ok_or_else(|| {
                format!(
                    "There is no column after {} on this task's route.",
                    from.name
                )
            }),
            None => board
                .into_iter()
                .find(|column| column.position > from.position)
                .ok_or_else(|| format!("There is no column after {}.", from.name)),
        };
    };

    let Some(named) = board
        .iter()
        .find(|column| column_name_key(&column.name) == wanted)
    else {
        let names: Vec<&str> = board.iter().map(|column| column.name.as_str()).collect();
        return Err(format!(
            "No column named \"{}\" on this board. Columns: {}.",
            js::trim(requested),
            names.join(", ")
        ));
    };
    let Some(from) = from else { return Ok(named) };
    if named.id == from.id {
        return Err(format!("The task is already in {}.", named.name));
    }
    if let Some(route) = route
        && is_forward_of(named, from.position)
        && !is_on_route(columns, route, &named.id)
    {
        return Ok(next_on_route(columns, route, &from.id).unwrap_or(named));
    }
    Ok(named)
}

/// The route of a task in a workflow. A task outside one has none, whatever its columns say.
#[must_use]
pub fn route_of(task: &Task) -> Option<Route<'_>> {
    let workflow_id = task.workflow_id.as_deref();
    workflow_id
        .is_some_and(|workflow_id| !workflow_id.is_empty())
        .then(|| task.into())
}
