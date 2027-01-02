//! What a phone's board shows of the workflow a task is in: its strip, what it waits for and its lock.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use kangentic_protocol::events::payloads::BoardTaskWorkflow;
use kangentic_shared_domain::project_boards::board_of_column;
use kangentic_shared_domain::workflows::{Route, next_on_route, refusals, route_columns};
use kangentic_shared_types::{SwimlaneRole, Task, Workflow, WorkflowState, WorkflowSummary};

use crate::app::{Asked, PhoneApp};

const STAGE: &[(&str, &str)] = &[("stage", "workflow_facts")];

/// By task, the facts of those that are in a workflow. A board without one reads nothing.
///
/// A workflow can belong to another project. When that one cannot be read, its tasks here go without a strip.
///
/// # Errors
/// When the columns of the board itself cannot be read.
pub fn workflow_wire_facts(
    app: &PhoneApp,
    project_id: &str,
    tasks: &[Task],
) -> Asked<HashMap<String, BoardTaskWorkflow>> {
    let in_workflows = tasks.iter().filter_map(|task| {
        let workflow_id = task.workflow_id.as_deref().filter(|id| !id.is_empty())?;
        Some((task, workflow_id))
    });
    let in_workflows: Vec<_> = in_workflows.collect();
    let mut facts = HashMap::new();
    if in_workflows.is_empty() {
        return Ok(facts);
    }
    let columns = app.boards.columns(project_id)?;
    let mut summaries_by_home: HashMap<&str, HashMap<String, WorkflowSummary>> = HashMap::new();
    // The summaries leave out a workflow that is complete.
    let mut finished_by_id: HashMap<&str, Option<Workflow>> = HashMap::new();
    for (task, workflow_id) in in_workflows {
        let home_id = task.workflow_project_id.as_deref().unwrap_or(project_id);
        let summaries = summaries_by_home.entry(home_id).or_insert_with(|| {
            let summaries = app.workflows.summaries(home_id).unwrap_or_else(|error| {
                app.reports.failed(&*error, STAGE);
                Vec::new()
            });
            let by_id = summaries
                .into_iter()
                .map(|summary| (summary.workflow.id.clone(), summary));
            by_id.collect()
        });
        let summary = summaries.get(workflow_id);
        let workflow = if let Some(summary) = summary {
            &summary.workflow
        } else {
            let finished = match finished_by_id.entry(workflow_id) {
                Entry::Occupied(known) => known.into_mut(),
                Entry::Vacant(unknown) => {
                    let read = app.workflows.workflow_of_task(task, project_id);
                    unknown.insert(read.unwrap_or_else(|error| {
                        app.reports.failed(&*error, STAGE);
                        None
                    }))
                }
            };
            let Some(finished) = finished else {
                continue;
            };
            finished
        };
        let column = columns.iter().find(|column| column.id == task.swimlane_id);
        let is_running = workflow.state == WorkflowState::Running;
        let is_stopped =
            is_running && column.is_some_and(|column| app.workflows.is_task_stopped(task, column));
        let role = column.and_then(|column| column.role.as_ref());
        let is_done = role.is_some_and(|role| *role == SwimlaneRole::Done);
        let route = Route::from(task);
        // Another board has columns of the same roles and order.
        let own_board = board_of_column(&columns, Some(&task.swimlane_id));
        // A phone moves a stopped card only to the next column on its route.
        let gate = is_stopped
            .then(|| next_on_route(&own_board, route, &task.swimlane_id))
            .flatten();
        let on_board = summary.and_then(|summary| summary.board_tasks.get(&task.id));
        let wire = BoardTaskWorkflow {
            id: workflow.id.clone(),
            title: workflow.title.clone(),
            project_id: home_id.to_owned(),
            state: workflow.state.as_str().to_owned(),
            color_slot: workflow.color_slot.get(),
            route: route_columns(&own_board, route)
                .into_iter()
                .map(|column| column.id.clone())
                .collect(),
            waiting_for: on_board.map_or_else(Vec::new, |task| task.waiting_for.clone()),
            // As on the desktop's board: only a card in motion is locked. One in Done may be reopened.
            lock_reason: (is_running && !is_stopped && !is_done)
                .then(|| refusals::pause_to_move().english()),
            gate_target_id: gate.map(|column| column.id.clone()),
            automations_pausable: Some(!is_running && workflow.state != WorkflowState::Paused),
        };
        facts.insert(task.id.clone(), wire);
    }
    Ok(facts)
}
