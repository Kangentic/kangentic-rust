//! Points the route and the waits of a task at the board it moved to (`workflow-board-remap.ts` of 0.77.0).
//!
//! Both name columns by their ids, and a column belongs to one board. On another board they mean the column with the
//! same role, or else with the same name.

use std::borrow::Cow;

use kangentic_db_repositories::{RepositoryError, TaskRepository, column_name_key};
use kangentic_shared_domain::workflows::refusals::{self, workflow_task_label};
use kangentic_shared_types::{Swimlane, SwimlaneRole, Task, WorkflowDraftTask};

use super::board::TaskRoute;
use super::lanes::board_id_of;
use crate::service::home::given;
use crate::turn::step_condition::has_role;
use crate::workflows::Workflows;

/// The columns a task visits, and those among them where it waits for a person.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RouteAndWaits {
    route: TaskRoute,
    waits: Vec<String>,
}

impl From<&Task> for RouteAndWaits {
    fn from(task: &Task) -> Self {
        Self {
            route: TaskRoute::of(task),
            waits: task.wait_swimlane_ids.clone(),
        }
    }
}

impl From<&WorkflowDraftTask> for RouteAndWaits {
    fn from(planned: &WorkflowDraftTask) -> Self {
        Self {
            route: TaskRoute {
                start: planned.route_start_swimlane_id.clone(),
                last: planned.route_last_swimlane_id.clone(),
                skipped: planned.skipped_swimlane_ids.clone(),
            },
            waits: planned.wait_swimlane_ids.clone(),
        }
    }
}

/// A route on another board.
struct Remapped<'a> {
    on_board: RouteAndWaits,
    /// The columns it waited in that the board has none for. One that is gone from the project held nothing before
    /// either, and is not among them.
    lost_waits: Vec<&'a Swimlane>,
}

/// The column of a board that stands for `column` there.
fn counterpart_on<'a>(
    columns: &'a [Swimlane],
    board_id: &str,
    column: &'a Swimlane,
) -> Option<&'a Swimlane> {
    // So a second run after the write gives the same answer.
    if column.board_id == board_id {
        return Some(column);
    }
    let mut on_board = columns
        .iter()
        .filter(|candidate| candidate.board_id == board_id && !candidate.is_ghost);
    let role = column
        .role
        .as_ref()
        .filter(|role| !role.as_str().is_empty());
    if let Some(role) = role {
        return on_board.find(|candidate| candidate.role.as_ref() == Some(role));
    }
    let name = column_name_key(&column.name);
    on_board.find(|candidate| column_name_key(&candidate.name) == name)
}

/// `routeOnBoard`
fn route_on_board<'a>(
    source: &RouteAndWaits,
    columns: &'a [Swimlane],
    board_id: &str,
) -> Remapped<'a> {
    let by_id = |id: &String| columns.iter().find(|column| column.id == *id);
    let matched = |id: &String| counterpart_on(columns, board_id, by_id(id)?);
    let ids = |ids: &[String]| -> Vec<String> {
        let found = ids.iter().filter_map(matched);
        found.map(|column| column.id.clone()).collect()
    };
    let RouteAndWaits { route, waits } = source;
    let start = route.start.as_ref().and_then(matched);
    let last = route.last.as_ref().and_then(matched);
    // The board may have the two in the other order. A route with an open end still runs, and one that ends before it
    // starts never does.
    let in_order = match (start, last) {
        (Some(start), Some(last)) => start.position <= last.position,
        _ => true,
    };
    let id_of = |column: Option<&Swimlane>| column.map(|column| column.id.clone());
    let lost = waits.iter().filter(|id| matched(id).is_none());
    Remapped {
        on_board: RouteAndWaits {
            route: TaskRoute {
                start: id_of(start),
                last: id_of(last.filter(|_| in_order)),
                skipped: ids(&route.skipped),
            },
            waits: ids(waits),
        },
        lost_waits: lost.filter_map(by_id).collect(),
    }
}

/// The two columns of a workflow task's move to another board. `None` for a move that changes no route.
fn board_change<'a>(
    task: &Task,
    columns: &'a [Swimlane],
    to_swimlane_id: &str,
) -> Option<(&'a Swimlane, &'a Swimlane)> {
    given(task.workflow_id.as_ref())?;
    let column = |id: &str| columns.iter().find(|column| column.id == id);
    let (from, to) = (column(&task.swimlane_id)?, column(to_swimlane_id)?);
    (from.board_id != to.board_id).then_some((from, to))
}

/// `boardMoveWaitRefusal`: why a task cannot move to another board.
///
/// A wait is the user's gate, so a move never drops one that is still ahead. One behind the task has done its work,
/// unless the move takes the task back before it. To Do starts the route over, and Done ends it.
pub(crate) fn board_move_wait_refusal(
    task: &Task,
    columns: &[Swimlane],
    to_swimlane_id: &str,
) -> Option<String> {
    let (from, to) = board_change(task, columns, to_swimlane_id)?;
    if has_role(to, SwimlaneRole::Done) {
        return None;
    }
    let reached = if has_role(to, SwimlaneRole::Todo) {
        -1.0
    } else {
        let lands_at = counterpart_on(columns, &from.board_id, to).unwrap_or(from);
        from.position.get().min(lands_at.position.get())
    };
    let remapped = route_on_board(&task.into(), columns, &to.board_id);
    let mut lost = remapped.lost_waits.into_iter();
    let lost = lost.find(|column| column.position.get() > reached)?;
    let label = workflow_task_label(Some(task.display_id), &task.title);
    Some(refusals::wait_not_on_board(&label, &lost.name).english())
}

fn write_route(
    tasks: &TaskRepository<'_>,
    task_id: &str,
    RouteAndWaits { route, waits }: &RouteAndWaits,
) -> Result<(), RepositoryError> {
    let (start, last) = (route.start.as_deref(), route.last.as_deref());
    tasks.set_route(task_id, start, last, &route.skipped)?;
    tasks.set_waits(task_id, waits)
}

/// `remapRouteToBoard`: points the route and the waits of a moved task at its new board. `task` is the row from before
/// the move. Call it right after the move, so that nobody reads a task on one board with the route of another.
///
/// # Errors
/// When the database cannot be written.
pub fn remap_route_to_board(
    tasks: &TaskRepository<'_>,
    task: &Task,
    columns: &[Swimlane],
    to_swimlane_id: &str,
) -> Result<(), RepositoryError> {
    let Some((_, to)) = board_change(task, columns, to_swimlane_id) else {
        return Ok(());
    };
    let remapped = route_on_board(&task.into(), columns, &to.board_id);
    write_route(tasks, &task.id, &remapped.on_board)
}

/// `restoreRouteAfterRollback`: undoes [`remap_route_to_board`] for a move that failed. `task` is the same row.
///
/// # Errors
/// When the database cannot be written.
pub fn restore_route_after_rollback(
    tasks: &TaskRepository<'_>,
    task: &Task,
    columns: &[Swimlane],
    to_swimlane_id: &str,
) -> Result<(), RepositoryError> {
    match board_change(task, columns, to_swimlane_id) {
        Some(_) => write_route(tasks, &task.id, &task.into()),
        None => Ok(()),
    }
}

impl Workflows {
    /// `plannedOnItsBoard`: a planned task as its card stands now, and the waits its board has no column for. A card
    /// that a plan takes in may move to another board before the start, and the plan still names the columns it left.
    /// `columns` are those of the board it is on.
    pub(crate) fn planned_on_its_board<'a>(
        &self,
        project_id: &str,
        planned: &'a WorkflowDraftTask,
        columns: &[Swimlane],
    ) -> (Cow<'a, WorkflowDraftTask>, Vec<Swimlane>) {
        let unchanged = (Cow::Borrowed(planned), Vec::new());
        let Some(board_id) = board_id_of(columns) else {
            return unchanged;
        };
        if given(planned.existing_task_id.as_ref()).is_none() {
            return unchanged;
        }
        let all = self.safe_columns(project_id);
        let source = RouteAndWaits::from(planned);
        let RouteAndWaits { route, waits } = &source;
        let mut named = [&route.start, &route.last]
            .into_iter()
            .flatten()
            .chain(&route.skipped)
            .chain(waits);
        let is_elsewhere = |id: &String| {
            let column = all.iter().find(|column| column.id == *id);
            column.is_some_and(|column| column.board_id != board_id)
        };
        if !named.any(is_elsewhere) {
            return unchanged;
        }
        let Remapped {
            on_board,
            lost_waits,
        } = route_on_board(&source, &all, board_id);
        let remapped = WorkflowDraftTask {
            route_start_swimlane_id: on_board.route.start,
            route_last_swimlane_id: on_board.route.last,
            skipped_swimlane_ids: on_board.route.skipped,
            wait_swimlane_ids: on_board.waits,
            ..planned.clone()
        };
        let lost_waits = lost_waits.into_iter().cloned().collect();
        (Cow::Owned(remapped), lost_waits)
    }
}
