//! `src/main/workflows/engine/workflow-engine-core.ts`: which tasks of the workflows start now, and which
//! workflows are complete. It decides from a snapshot and changes nothing.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use kangentic_i18n::compare_text;
use kangentic_shared_types::Number;
use kangentic_shared_types::WorkflowState;
use serde::{Deserialize, Serialize};

/// Where a task stands on its board.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CorePlace {
    Todo,
    Working,
    Done,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreTask {
    pub project_id: String,
    pub task_id: String,
    pub display_id: Number,
    pub place: CorePlace,
    pub todo_position: Number,
    pub start_column_id: Option<String>,
    /// Whether the start puts an agent to work, which needs a free slot.
    pub start_takes_slot: bool,
    pub archived_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreReopenedTask {
    pub task_id: String,
    pub reopened_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreLink {
    pub blocker_project_id: String,
    pub blocker_task_id: String,
    pub blocked_project_id: String,
    pub blocked_task_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreWorkflow {
    pub workflow_id: String,
    pub home_project_id: String,
    pub state: WorkflowState,
    pub started_at: Option<String>,
    pub tasks: Vec<CoreTask>,
    pub links: Vec<CoreLink>,
    /// Links with an end that is proven to be gone.
    pub gone_links: Vec<CoreLink>,
    /// The tasks whose reopening paused the workflow. `None` for a pause by hand.
    pub reopened_tasks: Option<Vec<CoreReopenedTask>>,
}

/// What the host of the engine does next.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum CoreIntent {
    Start {
        workflow_id: String,
        home_project_id: String,
        project_id: String,
        task_id: String,
        to_swimlane_id: String,
        takes_slot: bool,
    },
    Complete {
        workflow_id: String,
        home_project_id: String,
    },
    DropLinks {
        workflow_id: String,
        home_project_id: String,
        links: Vec<CoreLink>,
    },
    ResumeReopened {
        workflow_id: String,
        home_project_id: String,
        task_ids: Vec<String>,
        waited_on: Vec<CoreReopenedTask>,
    },
}

/// The key of a task in the set of starts that are under way.
#[must_use]
pub fn in_flight_key(project_id: &str, task_id: &str) -> String {
    format!("{project_id}\n{task_id}")
}

pub fn blockers_of<'workflow>(
    workflow: &'workflow CoreWorkflow,
    project_id: &str,
    task_id: &str,
) -> impl Iterator<Item = &'workflow CoreLink> {
    workflow.links.iter().filter(move |link| {
        link.blocked_task_id == task_id && link.blocked_project_id == project_id
    })
}

/// Whether every task this one waits for is in Done. A blocker the snapshot lacks is not.
#[must_use]
pub fn blockers_done(workflow: &CoreWorkflow, project_id: &str, task_id: &str) -> bool {
    let places: HashMap<_, _> = workflow
        .tasks
        .iter()
        .map(|task| {
            (
                (task.project_id.as_str(), task.task_id.as_str()),
                task.place,
            )
        })
        .collect();
    blockers_of(workflow, project_id, task_id).all(|link| {
        places.get(&(
            link.blocker_project_id.as_str(),
            link.blocker_task_id.as_str(),
        )) == Some(&CorePlace::Done)
    })
}

/// The tasks in To Do that wait for nothing, in To Do's order, each with the column it starts in.
fn ready(workflow: &CoreWorkflow) -> Vec<(&CoreTask, &str)> {
    let mut ready: Vec<_> = workflow
        .tasks
        .iter()
        .filter(|task| task.place == CorePlace::Todo)
        .filter_map(|task| Some((task, task.start_column_id.as_deref()?)))
        .filter(|(task, _)| blockers_done(workflow, &task.project_id, &task.task_id))
        .collect();
    ready.sort_by(|(left, _), (right, _)| {
        left.todo_position
            .partial_cmp(&right.todo_position)
            .unwrap_or(Ordering::Equal)
    });
    ready
}

#[must_use]
pub fn ready_tasks(workflow: &CoreWorkflow) -> Vec<&CoreTask> {
    ready(workflow).into_iter().map(|(task, _)| task).collect()
}

/// Whether every task is in Done. A workflow with no task never is.
#[must_use]
pub fn is_complete(workflow: &CoreWorkflow) -> bool {
    !workflow.tasks.is_empty()
        && workflow
            .tasks
            .iter()
            .all(|task| task.place == CorePlace::Done)
}

/// How many more agents a column has room for, by project and column.
pub type ColumnRoom<'a> = &'a dyn Fn(&str, &str) -> f64;

/// One look at every workflow. The one started first is served first when slots are short.
#[must_use]
pub fn plan_pass(
    workflows: &[CoreWorkflow],
    free_slots: u32,
    in_flight: &HashSet<String>,
    column_room: Option<ColumnRoom<'_>>,
) -> Vec<CoreIntent> {
    let mut intents = Vec::new();
    let mut slots = free_slots;
    let mut spent_room: HashMap<(&str, &str), u32> = HashMap::new();
    let started_at = |workflow: &CoreWorkflow| workflow.started_at.clone().unwrap_or_default();
    let mut ordered: Vec<_> = workflows.iter().collect();
    ordered.sort_by(|left, right| compare_text(&started_at(left), &started_at(right)));
    for workflow in ordered {
        if !matches!(
            workflow.state,
            WorkflowState::Running | WorkflowState::Paused
        ) {
            continue;
        }
        let workflow_id = || workflow.workflow_id.clone();
        let home_project_id = || workflow.home_project_id.clone();
        if !workflow.gone_links.is_empty() {
            intents.push(CoreIntent::DropLinks {
                workflow_id: workflow_id(),
                home_project_id: home_project_id(),
                links: workflow.gone_links.clone(),
            });
        }
        if is_complete(workflow) {
            intents.push(CoreIntent::Complete {
                workflow_id: workflow_id(),
                home_project_id: home_project_id(),
            });
            continue;
        }
        if workflow.state == WorkflowState::Paused {
            intents.extend(reopen_resume(workflow));
            continue;
        }
        for (task, column_id) in ready(workflow) {
            if in_flight.contains(&in_flight_key(&task.project_id, &task.task_id)) {
                continue;
            }
            if task.start_takes_slot {
                if slots == 0 {
                    continue;
                }
                let spent = spent_room.entry((&task.project_id, column_id)).or_default();
                if column_room
                    .is_some_and(|room| f64::from(*spent) >= room(&task.project_id, column_id))
                {
                    continue;
                }
                *spent += 1;
                slots -= 1;
            }
            intents.push(CoreIntent::Start {
                workflow_id: workflow_id(),
                home_project_id: home_project_id(),
                project_id: task.project_id.clone(),
                task_id: task.task_id.clone(),
                to_swimlane_id: column_id.to_owned(),
                takes_slot: task.start_takes_slot,
            });
        }
    }
    intents
}

/// The resume of a workflow a reopened task paused, once every such task is back in Done. A task that left
/// the workflow is not waited for.
#[must_use]
pub fn reopen_resume(workflow: &CoreWorkflow) -> Option<CoreIntent> {
    let waited_on = workflow
        .reopened_tasks
        .as_ref()
        .filter(|tasks| !tasks.is_empty())?;
    if workflow.state != WorkflowState::Paused {
        return None;
    }
    let by_id: HashMap<_, _> = workflow
        .tasks
        .iter()
        .map(|task| (&task.task_id, task))
        .collect();
    let mut task_ids = Vec::new();
    for reopened in waited_on {
        let Some(task) = by_id.get(&reopened.task_id) else {
            continue;
        };
        // Both are UTC ISO texts, which sort as the times do.
        let is_back = task.place == CorePlace::Done
            && task
                .archived_at
                .as_ref()
                .is_some_and(|archived_at| *archived_at > reopened.reopened_at);
        if !is_back {
            return None;
        }
        task_ids.push(reopened.task_id.clone());
    }
    Some(CoreIntent::ResumeReopened {
        workflow_id: workflow.workflow_id.clone(),
        home_project_id: workflow.home_project_id.clone(),
        task_ids,
        waited_on: waited_on.clone(),
    })
}

/// Whether a link from `blocker` to `blocked` would close a loop. `links` are pairs in that order.
#[must_use]
pub fn would_create_cycle<'link>(
    links: impl IntoIterator<Item = (&'link str, &'link str)>,
    blocker_task_id: &str,
    blocked_task_id: &str,
) -> bool {
    let mut dependents: HashMap<&str, Vec<&str>> = HashMap::new();
    for (blocker, blocked) in links {
        dependents.entry(blocker).or_default().push(blocked);
    }
    let mut stack = vec![blocked_task_id];
    let mut seen = HashSet::new();
    while let Some(current) = stack.pop() {
        if current == blocker_task_id {
            return true;
        }
        if seen.insert(current) {
            stack.extend(dependents.get(current).into_iter().flatten());
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn plans_a_pass() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "workflow-plan-pass") {
            let workflows: Vec<CoreWorkflow> = case.argument(0);
            let in_flight: HashSet<String> = case.argument(2);
            let rooms: Option<HashMap<String, f64>> = case.argument(3);
            let room = |project_id: &str, column_id: &str| {
                let rooms = rooms
                    .as_ref()
                    .and_then(|rooms| rooms.get(&format!("{project_id}:{column_id}")));
                rooms.copied().unwrap_or(f64::INFINITY)
            };
            let column_room = rooms.is_some().then_some(&room as ColumnRoom<'_>);
            case.assert_returns(&plan_pass(
                &workflows,
                case.argument(1),
                &in_flight,
                column_room,
            ));
        }
    }

    #[test]
    fn reads_one_workflow() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "workflow-facts") {
            let workflow: CoreWorkflow = case.argument(0);
            let of_each: Vec<_> = workflow
                .tasks
                .iter()
                .map(|task| {
                    let blockers: Vec<_> =
                        blockers_of(&workflow, &task.project_id, &task.task_id).collect();
                    let is_free = blockers_done(&workflow, &task.project_id, &task.task_id);
                    (
                        in_flight_key(&task.project_id, &task.task_id),
                        blockers,
                        is_free,
                    )
                })
                .collect();
            let ready: Vec<_> = ready_tasks(&workflow)
                .iter()
                .map(|task| &task.task_id)
                .collect();
            case.assert_returns(&(
                of_each,
                ready,
                is_complete(&workflow),
                reopen_resume(&workflow),
            ));
        }
    }

    #[test]
    fn finds_a_loop() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "workflow-cycle") {
            let links: Vec<(String, String)> = case.argument(0);
            let links = links
                .iter()
                .map(|(blocker, blocked)| (blocker.as_str(), blocked.as_str()));
            let (blocker, blocked): (String, String) = (case.argument(1), case.argument(2));
            case.assert_returns(&would_create_cycle(links, &blocker, &blocked));
        }
    }
}
