//! A task's route: the columns between To Do and Done it goes through on its board.

use std::collections::{HashMap, HashSet};

use kangentic_shared_types::{
    Number, Swimlane, SwimlaneRole, Task, WorkflowBoardEnds, WorkflowColumnEnd, WorkflowDraftTask,
    WorkflowRouteStep, WorkflowRouteStepState, WorkflowStepWait, WorkflowStepWaitValue,
    WorkflowTaskPlace,
};
use serde::{Deserialize, Serialize};

/// A route as a task stores it. `None` is the board's first or last column.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RouteFields {
    pub route_start_swimlane_id: Option<String>,
    pub route_last_swimlane_id: Option<String>,
    pub skipped_swimlane_ids: Vec<String>,
}

/// The route of a task, a planned task or [`RouteFields`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Route<'a> {
    pub start: Option<&'a str>,
    pub last: Option<&'a str>,
    pub skipped: &'a [String],
}

macro_rules! route_from {
    ($($fields:ty),*) => {$(
        impl<'a> From<&'a $fields> for Route<'a> {
            fn from(fields: &'a $fields) -> Self {
                Self {
                    start: fields.route_start_swimlane_id.as_deref(),
                    last: fields.route_last_swimlane_id.as_deref(),
                    skipped: &fields.skipped_swimlane_ids,
                }
            }
        }
    )*};
}
route_from!(RouteFields, Task, WorkflowDraftTask);

fn has_role(column: &Swimlane, role: SwimlaneRole) -> bool {
    column
        .role
        .as_ref()
        .is_some_and(|column_role| *column_role == role)
}

/// The columns a route can go through, in board order.
#[must_use]
pub fn route_candidates(columns: &[Swimlane]) -> Vec<&Swimlane> {
    let mut candidates: Vec<&Swimlane> = columns
        .iter()
        .filter(|column| {
            !column.is_archived
                && !column.is_ghost
                && !has_role(column, SwimlaneRole::Todo)
                && !has_role(column, SwimlaneRole::Done)
        })
        .collect();
    candidates.sort_by(|left, right| left.position.get().total_cmp(&right.position.get()));
    candidates
}

fn end_column(columns: &[Swimlane], role: SwimlaneRole) -> Option<&Swimlane> {
    columns
        .iter()
        .find(|column| has_role(column, role) && !column.is_ghost)
}

#[must_use]
pub fn done_column(columns: &[Swimlane]) -> Option<&Swimlane> {
    end_column(columns, SwimlaneRole::Done)
}

#[must_use]
pub fn todo_column(columns: &[Swimlane]) -> Option<&Swimlane> {
    end_column(columns, SwimlaneRole::Todo)
}

/// The columns of a route, in board order. A first or last column that is gone counts as not set.
#[must_use]
pub fn route_columns<'a>(columns: &'a [Swimlane], route: Route<'_>) -> Vec<&'a Swimlane> {
    let mut candidates = route_candidates(columns);
    let index_of = |id: Option<&str>| {
        let id = id.filter(|id| !id.is_empty())?;
        candidates.iter().position(|column| column.id == id)
    };
    let from = index_of(route.start).unwrap_or(0);
    let end = index_of(route.last).map_or(candidates.len(), |last| last + 1);
    candidates.truncate(end);
    candidates.drain(..from.min(end));
    candidates.retain(|column| !route.skipped.contains(&column.id));
    candidates
}

/// Where a task goes from a column.
#[must_use]
pub fn next_on_route<'a>(
    columns: &'a [Swimlane],
    route: Route<'_>,
    current_column_id: &str,
) -> Option<&'a Swimlane> {
    let current = columns.iter().find(|column| column.id == current_column_id);
    let steps = route_columns(columns, route);
    let next = match current {
        Some(current) if has_role(current, SwimlaneRole::Done) => return None,
        Some(current) if !has_role(current, SwimlaneRole::Todo) => steps
            .into_iter()
            .find(|column| column.position.get() > current.position.get()),
        _ => steps.first().copied(),
    };
    next.or_else(|| done_column(columns))
}

/// The column a task starts in.
#[must_use]
pub fn start_column<'a>(columns: &'a [Swimlane], route: Route<'_>) -> Option<&'a Swimlane> {
    let first = route_columns(columns, route).first().copied();
    first.or_else(|| done_column(columns))
}

#[must_use]
pub fn is_on_route(columns: &[Swimlane], route: Route<'_>, column_id: &str) -> bool {
    route_columns(columns, route)
        .iter()
        .any(|column| column.id == column_id)
}

/// Whether a column comes after a position on the board. Done always does.
#[must_use]
pub fn is_forward_of(target: &Swimlane, from_position: Number) -> bool {
    has_role(target, SwimlaneRole::Done) || target.position.get() > from_position.get()
}

/// The columns a task waits for the user in.
#[derive(Debug, Clone, Copy)]
pub struct RouteStepWaits<'a> {
    /// The task's own.
    pub asked: &'a [String],
    /// Those only a person moves a card out of.
    pub board: &'a HashSet<String>,
}

fn step(
    column: &Swimlane,
    state: WorkflowRouteStepState,
    finished_at: Option<&String>,
    waits: Option<RouteStepWaits<'_>>,
) -> WorkflowRouteStep {
    let wait: WorkflowStepWait = waits
        .filter(|_| state != WorkflowRouteStepState::Skipped)
        .and_then(|waits| {
            if waits.board.contains(&column.id) {
                Some(WorkflowStepWaitValue::Board)
            } else if waits.asked.contains(&column.id) {
                Some(WorkflowStepWaitValue::Asked)
            } else {
                None
            }
        });
    WorkflowRouteStep {
        swimlane_id: column.id.clone(),
        name: column.name.clone(),
        color: Some(column.color.clone()),
        icon: column.icon.clone(),
        state,
        finished_at: finished_at.cloned(),
        wait,
        plan: None,
    }
}

#[must_use]
pub fn board_ends(columns: &[Swimlane]) -> WorkflowBoardEnds {
    let end = |column: &Swimlane| WorkflowColumnEnd {
        swimlane_id: column.id.clone(),
        name: column.name.clone(),
        color: Some(column.color.clone()),
        icon: column.icon.clone(),
    };
    WorkflowBoardEnds {
        todo: todo_column(columns).map(end),
        done: done_column(columns).map(end),
    }
}

/// Where a task on the board is, which is never `Planned`.
#[must_use]
pub fn task_place(columns: &[Swimlane], task: &Task) -> WorkflowTaskPlace {
    let column = columns.iter().find(|column| column.id == task.swimlane_id);
    let is_in = |role| column.is_some_and(|column| has_role(column, role));
    let is_archived = task.archived_at.as_ref().is_some_and(|at| !at.is_empty());
    if is_archived || is_in(SwimlaneRole::Done) {
        WorkflowTaskPlace::Done
    } else if is_in(SwimlaneRole::Todo) {
        WorkflowTaskPlace::Todo
    } else {
        WorkflowTaskPlace::Working
    }
}

/// Every column between To Do and Done, and what it is to the task. `finished_at` is when the task left each.
#[must_use]
pub fn route_steps(
    columns: &[Swimlane],
    task: &Task,
    finished_at: &HashMap<String, String>,
    waits: Option<RouteStepWaits<'_>>,
) -> Vec<WorkflowRouteStep> {
    let place = task_place(columns, task);
    let on_route: HashSet<&str> = ids_of(&route_columns(columns, task.into()));
    let current = columns
        .iter()
        .find(|column| column.id == task.swimlane_id)
        .filter(|_| place == WorkflowTaskPlace::Working);
    let is_behind = |column: &Swimlane| {
        place == WorkflowTaskPlace::Done
            || current.is_some_and(|current| column.position.get() < current.position.get())
    };
    route_candidates(columns)
        .into_iter()
        .map(|column| {
            if current.is_some_and(|current| current.id == column.id) {
                step(column, WorkflowRouteStepState::Current, None, waits)
            } else if !on_route.contains(column.id.as_str()) {
                step(column, WorkflowRouteStepState::Skipped, None, waits)
            } else if is_behind(column) {
                let finished_at = finished_at.get(&column.id);
                step(column, WorkflowRouteStepState::Done, finished_at, waits)
            } else {
                step(column, WorkflowRouteStepState::Ahead, None, waits)
            }
        })
        .collect()
}

fn ids_of<'a>(columns: &[&'a Swimlane]) -> HashSet<&'a str> {
    columns.iter().map(|column| column.id.as_str()).collect()
}

/// The same for a task that is not on the board yet.
#[must_use]
pub fn planned_route_steps(
    columns: &[Swimlane],
    route: Route<'_>,
    waits: Option<RouteStepWaits<'_>>,
) -> Vec<WorkflowRouteStep> {
    let on_route = ids_of(&route_columns(columns, route));
    route_candidates(columns)
        .into_iter()
        .map(|column| {
            let state = if on_route.contains(column.id.as_str()) {
                WorkflowRouteStepState::Ahead
            } else {
                WorkflowRouteStepState::Skipped
            };
            step(column, state, None, waits)
        })
        .collect()
}

/// The route through exactly these columns. `None` when none of them can be on a route.
#[must_use]
pub fn route_from_columns(
    columns: &[Swimlane],
    included_column_ids: &[String],
) -> Option<RouteFields> {
    let candidates = route_candidates(columns);
    let is_included = |column: &&Swimlane| included_column_ids.contains(&column.id);
    let first = candidates.iter().position(is_included)?;
    let last = candidates.iter().rposition(is_included)?;
    Some(RouteFields {
        route_start_swimlane_id: (first > 0).then(|| candidates[first].id.clone()),
        route_last_swimlane_id: (last + 1 < candidates.len()).then(|| candidates[last].id.clone()),
        skipped_swimlane_ids: candidates[first..=last]
            .iter()
            .filter(|column| !is_included(column))
            .map(|column| column.id.clone())
            .collect(),
    })
}
