//! The columns a task waits for a person in: `workflow-wait.ts`.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::LazyLock;

use indexmap::IndexSet;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js;
use kangentic_shared_domain::workflows::{
    Route, done_column, refusals, route_candidates, route_columns, todo_column,
};
use kangentic_shared_types::{AutomationTrigger, ColumnAutomation, PlanApproval, Swimlane, Task};

use crate::app::AutomationRules;
use crate::error::{Result, WorkflowError};
use crate::turn::step_condition::{StepExitRow, column_exit_rows, is_send_back_only};
use crate::workflows::Workflows;

/// Said of a column with no description that only a person moves a card out of.
pub const PERSON_GATE_LINE: &str = "Only a person moves a card out of it.";

static SPACES: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\s+", ""));

/// The column's description on one line. `None` when it says nothing.
pub(crate) fn column_purpose(column: &Swimlane) -> Option<String> {
    let on_one_line = SPACES.replace_all(column.description.as_deref()?, " ");
    let purpose = js::trim(&on_one_line);
    (!purpose.is_empty()).then(|| purpose.to_owned())
}

/// Whether the task waits for a person in the column.
pub(crate) fn waits_at(task: &Task, column: &Swimlane, exit_rows: &[StepExitRow]) -> bool {
    task.wait_swimlane_ids.contains(&column.id) || is_send_back_only(column, exit_rows)
}

/// `boardWaitColumnIds`: the columns whose own automations leave a task there for a person.
pub(crate) fn board_wait_column_ids(
    rules: &dyn AutomationRules,
    columns: &[Swimlane],
    mut turn_end_rows_of: impl FnMut(&str) -> Result<Rc<[ColumnAutomation]>>,
    route: Option<Route<'_>>,
) -> Result<IndexSet<String>> {
    let mut ids = IndexSet::new();
    for column in route_candidates(columns) {
        let rows = turn_end_rows_of(&column.id)?;
        let exits = column_exit_rows(rules, &rows, columns, column, route, |_| None);
        if is_send_back_only(column, &exits) {
            ids.insert(column.id.clone());
        }
    }
    Ok(ids)
}

/// `boardWaitReader`: reads the automations of each column once.
pub(crate) struct BoardWaitReader<'a> {
    workflows: &'a Workflows,
    turn_end_rows: RefCell<HashMap<String, Rc<[ColumnAutomation]>>>,
}

impl BoardWaitReader<'_> {
    /// None when the board cannot be read.
    pub(crate) fn read(
        &self,
        project_id: &str,
        columns: &[Swimlane],
        route: Option<Route<'_>>,
    ) -> IndexSet<String> {
        self.try_read(project_id, columns, route)
            .unwrap_or_else(|error| {
                self.workflows.report(&error, "board_waits_read");
                IndexSet::new()
            })
    }

    fn try_read(
        &self,
        project_id: &str,
        columns: &[Swimlane],
        route: Option<Route<'_>>,
    ) -> Result<IndexSet<String>> {
        let Some(database) = self.workflows.existing_database(project_id)? else {
            return Ok(IndexSet::new());
        };
        let automations = self.workflows.automations_in(&database);
        let rows_of = |column_id: &str| -> Result<Rc<[ColumnAutomation]>> {
            if let Some(rows) = self.turn_end_rows.borrow().get(column_id) {
                return Ok(rows.clone());
            }
            let rows: Rc<[ColumnAutomation]> = automations
                .get_for_trigger(column_id, AutomationTrigger::TurnEnd)?
                .into();
            self.turn_end_rows
                .borrow_mut()
                .insert(column_id.to_owned(), rows.clone());
            Ok(rows)
        };
        board_wait_column_ids(
            &*self.workflows.app.automation_rules,
            columns,
            rows_of,
            route,
        )
    }

    /// `askedWaits`: the waits that somebody asked for, and not the board.
    pub(crate) fn asked_waits(
        &self,
        project_id: &str,
        columns: &[Swimlane],
        route: Route<'_>,
        wait_ids: &[String],
    ) -> Vec<String> {
        if wait_ids.is_empty() {
            return Vec::new();
        }
        let board_waits = self.read(project_id, columns, Some(route));
        let asked = wait_ids.iter().filter(|id| !board_waits.contains(*id));
        asked.cloned().collect()
    }
}

impl Workflows {
    /// `readBoardWaits`: the columns of the task's route that only a person moves a card out of. None when the board
    /// cannot be read.
    #[must_use]
    pub fn board_waits(
        &self,
        project_id: &str,
        columns: &[Swimlane],
        task: &Task,
    ) -> HashSet<String> {
        let waits = self.board_wait_reader();
        waits
            .read(project_id, columns, Some(task.into()))
            .into_iter()
            .collect()
    }

    pub(crate) fn board_wait_reader(&self) -> BoardWaitReader<'_> {
        BoardWaitReader {
            workflows: self,
            turn_end_rows: RefCell::default(),
        }
    }
}

/// How a refusal names the task it is about.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Refusing<'a> {
    pub(crate) label: &'a str,
    /// What the refusal starts with.
    pub(crate) prefix: &'a str,
}

impl Refusing<'_> {
    pub(crate) fn because(&self, reason: &str) -> WorkflowError {
        WorkflowError::request(format!("{}{reason}", self.prefix))
    }
}

/// `resolveWaitNames`: the ids of the columns an agent named.
pub(crate) fn resolve_wait_names(
    columns: &[Swimlane],
    route: Route<'_>,
    names: &[String],
    refusing: Refusing<'_>,
) -> Result<Vec<String>> {
    let mut ids: Vec<String> = Vec::new();
    let key = |name: &str| js::trim(name).to_lowercase();
    for name in names {
        if js::trim(name).is_empty() {
            continue;
        }
        let wanted = key(name);
        let named = columns
            .iter()
            .find(|column| !column.is_ghost && key(&column.name) == wanted);
        let Some(column) = named else {
            let candidates = route_candidates(columns);
            let usable: Vec<&str> = candidates
                .iter()
                .map(|column| column.name.as_str())
                .collect();
            return Err(refusing.because(&format!(
                "wait \"{name}\" is not a column on that task's board. Use one of: {}.",
                usable.join(", ")
            )));
        };
        if !ids.contains(&column.id) {
            ids.push(column.id.clone());
        }
    }
    refuse_wait_ids(columns, route, &ids, refusing)?;
    Ok(ids)
}

/// `refuseWaitIds`: refuses a wait in a column the task does not visit.
pub(crate) fn refuse_wait_ids(
    columns: &[Swimlane],
    route: Route<'_>,
    ids: &[String],
    refusing: Refusing<'_>,
) -> Result<()> {
    let candidates = route_candidates(columns);
    let on_route = route_columns(columns, route);
    let name_of = |column: Option<&&Swimlane>| column.map(|column| column.name.clone());
    for id in ids {
        let Some(column) = candidates.iter().find(|column| column.id == *id) else {
            let first = todo_column(columns).map_or("To Do", |column| &column.name);
            let done = done_column(columns).map_or("Done", |column| &column.name);
            return Err(refusing.because(&refusals::wait_ends(first, done).english()));
        };
        if route.skipped.contains(id) {
            return Err(refusing.because(&refusals::wait_in_skip(&column.name).english()));
        }
        if !on_route.iter().any(|visited| visited.id == *id) {
            let first = name_of(on_route.first())
                .or_else(|| name_of(candidates.first()))
                .unwrap_or_default();
            let last = name_of(on_route.last()).unwrap_or_else(|| first.clone());
            let refusal = refusals::wait_off_route(&column.name, refusing.label, &first, &last);
            return Err(refusing.because(&refusal.english()));
        }
    }
    Ok(())
}

/// The waits of a task without its plan column, and the plan approval that takes that one's place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SplitWaits {
    pub(crate) waits: Vec<String>,
    pub(crate) plan_approval: Option<PlanApproval>,
    pub(crate) names_plan_step: bool,
}

/// `splitPlanStepWaits`: a wait in a plan column is manual plan approval.
pub(crate) fn split_plan_step_waits(
    columns: &[Swimlane],
    wait_ids: Vec<String>,
    plan_step_ids: &HashSet<String>,
    plan_approval: Option<PlanApproval>,
    prefix: &str,
) -> Result<SplitWaits> {
    let Some(plan_step_id) = wait_ids.iter().find(|id| plan_step_ids.contains(*id)) else {
        return Ok(SplitWaits {
            waits: wait_ids,
            plan_approval,
            names_plan_step: false,
        });
    };
    if plan_approval == Some(PlanApproval::Automatic) {
        let column = columns.iter().find(|column| column.id == *plan_step_id);
        let name = column.map_or(plan_step_id, |column| &column.name);
        let refusal = refusals::wait_plan_step_automatic(name).english();
        return Err(WorkflowError::request(format!("{prefix}{refusal}")));
    }
    let outside_plan = wait_ids
        .into_iter()
        .filter(|id| !plan_step_ids.contains(id));
    Ok(SplitWaits {
        waits: outside_plan.collect(),
        plan_approval: Some(PlanApproval::Manual),
        names_plan_step: true,
    })
}

/// `waitsOnRoute`: the waits in columns the task visits.
pub(crate) fn waits_on_route(
    columns: &[Swimlane],
    route: Route<'_>,
    wait_ids: &[String],
) -> Vec<String> {
    let on_route = route_columns(columns, route);
    let is_visited = |id: &&String| on_route.iter().any(|column| column.id == **id);
    wait_ids.iter().filter(is_visited).cloned().collect()
}
