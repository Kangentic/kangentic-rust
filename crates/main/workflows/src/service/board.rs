//! A board as the service reads it, and what it says about the route of a task.

use crate::app::Database;
use kangentic_shared_domain::js;
use kangentic_shared_domain::workflows::{
    Route, done_column, refusals, route_candidates, route_columns, task_place, todo_column,
};
use kangentic_shared_types::{Swimlane, SwimlaneRole, Task, WorkflowDraftTask, WorkflowTaskPlace};

use crate::error::{Result, WorkflowError};
use crate::service::home::given;
use crate::turn::step_condition::has_role;
use crate::workflows::Workflows;

/// `projectRepos`
pub(crate) struct Board {
    pub(crate) database: Database,
    pub(crate) columns: Vec<Swimlane>,
}

/// The columns a task visits, by their ids.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskRoute {
    pub start: Option<String>,
    pub last: Option<String>,
    pub skipped: Vec<String>,
}

impl TaskRoute {
    pub(crate) fn of(task: &Task) -> Self {
        Self {
            start: task.route_start_swimlane_id.clone(),
            last: task.route_last_swimlane_id.clone(),
            skipped: task.skipped_swimlane_ids.clone(),
        }
    }

    pub(crate) fn as_route(&self) -> Route<'_> {
        Route {
            start: self.start.as_deref(),
            last: self.last.as_deref(),
            skipped: &self.skipped,
        }
    }
}

/// A task of a workflow, or one that is about to join.
#[derive(Debug, Clone)]
pub(crate) struct ResolvedTask {
    pub(crate) project_id: String,
    pub(crate) task: Task,
    pub(crate) columns: Vec<Swimlane>,
}

impl ResolvedTask {
    /// `placeOf`
    pub(crate) fn place(&self) -> WorkflowTaskPlace {
        task_place(&self.columns, &self.task)
    }

    pub(crate) fn label(&self) -> String {
        format!("#{}", self.task.display_id)
    }
}

/// `isDoneOrArchived`
pub(super) fn is_done(task: &Task, columns: &[Swimlane]) -> bool {
    task_place(columns, task) == WorkflowTaskPlace::Done
}

/// `startedRouteRefusal`: a task in progress needs its column on its route.
pub(super) fn started_route_refusal(
    task: &Task,
    columns: &[Swimlane],
    route: Route<'_>,
) -> Option<String> {
    let column = columns
        .iter()
        .find(|column| column.id == task.swimlane_id)?;
    let is_an_end = has_role(column, SwimlaneRole::Todo) || has_role(column, SwimlaneRole::Done);
    let on_route = route_columns(columns, route);
    if is_an_end || on_route.iter().any(|visited| visited.id == column.id) {
        return None;
    }
    let name = &column.name;
    Some(format!(
        "#{} is in {name}, so its route must include {name}.",
        task.display_id
    ))
}

/// `routeColumnId`: `None` for a blank name.
pub(super) fn route_column_id(
    columns: &[Swimlane],
    name: Option<&str>,
    field: &str,
    label: &str,
) -> Result<Option<String>> {
    let key = |name: &str| js::trim(name).to_lowercase();
    let Some(name) = name.filter(|name| !js::trim(name).is_empty()) else {
        return Ok(None);
    };
    let candidates = route_candidates(columns);
    let wanted = key(name);
    if let Some(column) = candidates.iter().find(|column| key(&column.name) == wanted) {
        return Ok(Some(column.id.clone()));
    }
    let usable: Vec<&str> = candidates
        .iter()
        .map(|column| column.name.as_str())
        .collect();
    Err(WorkflowError::request(format!(
        "{label}: {field} \"{name}\" is not a column a route can use. Use one of: {}.",
        usable.join(", ")
    )))
}

/// The ids of the columns in a `skip` list, without blank names.
pub(super) fn skipped_ids(
    columns: &[Swimlane],
    names: &[String],
    label: &str,
) -> Result<Vec<String>> {
    let mut ids = Vec::new();
    for name in names {
        ids.extend(route_column_id(columns, Some(name), "skip", label)?);
    }
    Ok(ids)
}

/// `refuseReversedRoute`
pub(super) fn refuse_reversed_route(
    columns: &[Swimlane],
    route: Route<'_>,
    label: &str,
) -> Result<()> {
    let filled = |id: Option<&'_ str>| id.filter(|id| !id.is_empty()).map(str::to_owned);
    let (Some(start), Some(last)) = (filled(route.start), filled(route.last)) else {
        return Ok(());
    };
    let candidates = route_candidates(columns);
    // A column that is not a candidate counts as before the first, as with `findIndex`.
    let place_of = |id: &str| candidates.iter().position(|column| column.id == id);
    if place_of(&start) > place_of(&last) {
        return Err(WorkflowError::request(format!(
            "{label}: routeStart comes after routeLast on this board."
        )));
    }
    Ok(())
}

/// Each id once, in the order they came.
pub(super) fn each_once(ids: &[String]) -> Vec<String> {
    let mut once: Vec<String> = Vec::with_capacity(ids.len());
    for id in ids {
        if !once.contains(id) {
            once.push(id.clone());
        }
    }
    once
}

impl Workflows {
    pub(crate) fn board(&self, project_id: &str) -> Result<Board> {
        let database = self
            .existing_database(project_id)?
            .ok_or_else(|| WorkflowError::request("That board is no longer in Kangentic."))?;
        let columns = self.columns_in(&database).list_home()?;
        Ok(Board { database, columns })
    }

    /// `joinRefusal`: why a task cannot join a workflow.
    pub(crate) fn join_refusal(
        &self,
        task: &Task,
        columns: &[Swimlane],
        project_id: &str,
    ) -> Option<String> {
        let label = format!("#{}", task.display_id);
        if is_done(task, columns) {
            return Some(refusals::cannot_join_done(&label).english());
        }
        if self.is_in_workflow(task, project_id) {
            return Some(refusals::in_another_workflow(&label).english());
        }
        if todo_column(columns).is_none() || done_column(columns).is_none() {
            return Some(format!(
                "{label} is on a board with no To Do or no Done column, which a workflow needs."
            ));
        }
        None
    }

    /// `finishedTakeIn`: a done task that is in no workflow counts as finished when a plan takes it in.
    pub(super) fn is_finished_take_in(
        &self,
        task: &Task,
        columns: &[Swimlane],
        project_id: &str,
    ) -> bool {
        is_done(task, columns) && !self.is_in_workflow(task, project_id)
    }

    /// `plannedWaitRefusal`: why a planned task cannot wait for another.
    pub(crate) fn planned_wait_refusal(
        &self,
        planned: &WorkflowDraftTask,
        home_project_id: &str,
    ) -> Option<String> {
        let task_id = given(planned.existing_task_id.as_ref())?;
        let project_id = planned.project_id.as_deref().unwrap_or(home_project_id);
        let task = self.board_task(project_id, task_id)?;
        let columns = self.safe_columns(project_id);
        let mut column = columns
            .iter()
            .filter(|column| column.id == task.swimlane_id);
        if column
            .next()
            .is_some_and(|column| has_role(column, SwimlaneRole::Todo))
        {
            return None;
        }
        Some(refusals::cannot_wait(&format!("#{}", task.display_id)).english())
    }

    /// `resolveProjectId`: the project that `selector` names, or the workflow's own.
    ///
    /// # Errors
    /// When there is none, or the projects cannot be read.
    pub fn resolve_project_id(
        &self,
        home_project_id: &str,
        selector: Option<&str>,
    ) -> Result<String> {
        let Some(selector) = selector.filter(|selector| !js::trim(selector).is_empty()) else {
            return Ok(home_project_id.to_owned());
        };
        let id = js::trim(selector);
        let wanted = id.to_lowercase();
        let projects = self.app.projects.list()?;
        let named = projects
            .iter()
            .find(|project| project.id == id || js::trim(&project.name).to_lowercase() == wanted);
        if let Some(project) = named {
            return Ok(project.id.clone());
        }
        let names: Vec<&str> = projects
            .iter()
            .map(|project| project.name.as_str())
            .collect();
        Err(WorkflowError::request(format!(
            "No project named \"{selector}\". Projects: {}.",
            names.join(", ")
        )))
    }
}
