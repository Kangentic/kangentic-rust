//! The engine's plan of one pass, between the two modules that each have its plain data: `engine_app` reads the
//! workflows, and `workflow_engine_core` decides.

use std::cell::RefCell;
use std::collections::HashSet;

use kangentic_shared_types::WorkflowReopenedTask;
use kangentic_workflows::WorkflowError;
use kangentic_workflows::engine_app::{
    ColumnRoom, CoreIntent, CoreLink, CorePlace, CoreTask, CoreWorkflow, PassInput, StartIntent,
};
use kangentic_workflows::workflow_engine_core as rules;

/// `planPass`
///
/// # Errors
/// Only what `room` failed with first.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a number below zero leaves no place, as in the original"
)]
pub fn plan_pass(
    input: PassInput<'_>,
    room: &mut ColumnRoom<'_>,
) -> Result<Vec<CoreIntent>, WorkflowError> {
    let workflows: Vec<rules::CoreWorkflow> = input.workflows.iter().filter_map(workflow).collect();
    let in_flight: HashSet<String> = input
        .in_flight
        .iter()
        .map(|task| rules::in_flight_key(&task.project_id, &task.task_id))
        .collect();
    // The rules cannot fail, so a column that cannot be read has no room, and the pass comes to nothing after all.
    let (room, failure) = (RefCell::new(room), RefCell::new(None));
    let asked = |project_id: &str, column_id: &str| {
        let answer = (room.borrow_mut())(project_id, column_id);
        answer.unwrap_or_else(|error| {
            failure.borrow_mut().get_or_insert(error);
            0.0
        })
    };
    let intents = rules::plan_pass(
        &workflows,
        input.free_slots as u32,
        &in_flight,
        Some(&asked),
    );
    match failure.into_inner() {
        Some(error) => Err(error),
        None => Ok(intents.into_iter().map(intent).collect()),
    }
}

/// `None` for a state that this version does not know, which starts nothing.
fn workflow(workflow: &CoreWorkflow) -> Option<rules::CoreWorkflow> {
    let reopened = workflow.reopened_tasks.as_ref();
    Some(rules::CoreWorkflow {
        workflow_id: workflow.workflow_id.clone(),
        home_project_id: workflow.home_project_id.clone(),
        state: workflow.state.known()?,
        started_at: workflow.started_at.clone(),
        tasks: workflow.tasks.iter().map(task).collect(),
        links: workflow.links.iter().map(link).collect(),
        gone_links: workflow.gone_links.iter().map(link).collect(),
        reopened_tasks: reopened.map(|tasks| tasks.iter().map(reopened_task).collect()),
    })
}

fn task(task: &CoreTask) -> rules::CoreTask {
    rules::CoreTask {
        project_id: task.project_id.clone(),
        task_id: task.task_id.clone(),
        display_id: task.display_id,
        place: match task.place {
            CorePlace::Todo => rules::CorePlace::Todo,
            CorePlace::Working => rules::CorePlace::Working,
            CorePlace::Done => rules::CorePlace::Done,
        },
        todo_position: task.todo_position,
        start_column_id: task.start_column_id.clone(),
        start_takes_slot: task.start_takes_slot,
        archived_at: task.archived_at.clone(),
    }
}

fn link(link: &CoreLink) -> rules::CoreLink {
    rules::CoreLink {
        blocker_project_id: link.blocker_project_id.clone(),
        blocker_task_id: link.blocker_task_id.clone(),
        blocked_project_id: link.blocked_project_id.clone(),
        blocked_task_id: link.blocked_task_id.clone(),
    }
}

fn reopened_task(task: &WorkflowReopenedTask) -> rules::CoreReopenedTask {
    rules::CoreReopenedTask {
        task_id: task.task_id.clone(),
        reopened_at: task.reopened_at.clone(),
    }
}

fn intent(intent: rules::CoreIntent) -> CoreIntent {
    match intent {
        rules::CoreIntent::Start {
            workflow_id,
            home_project_id,
            project_id,
            task_id,
            to_swimlane_id,
            takes_slot,
        } => CoreIntent::Start(StartIntent {
            workflow_id,
            home_project_id,
            project_id,
            task_id,
            to_swimlane_id,
            takes_slot,
        }),
        rules::CoreIntent::Complete {
            workflow_id,
            home_project_id,
        } => CoreIntent::Complete {
            workflow_id,
            home_project_id,
        },
        rules::CoreIntent::DropLinks {
            workflow_id,
            home_project_id,
            links,
        } => CoreIntent::DropLinks {
            workflow_id,
            home_project_id,
            links: links
                .into_iter()
                .map(|link| CoreLink {
                    blocker_project_id: link.blocker_project_id,
                    blocker_task_id: link.blocker_task_id,
                    blocked_project_id: link.blocked_project_id,
                    blocked_task_id: link.blocked_task_id,
                })
                .collect(),
        },
        rules::CoreIntent::ResumeReopened {
            workflow_id,
            home_project_id,
            task_ids,
            waited_on,
        } => CoreIntent::ResumeReopened {
            workflow_id,
            home_project_id,
            task_ids,
            waited_on: waited_on
                .into_iter()
                .map(|task| WorkflowReopenedTask {
                    task_id: task.task_id,
                    reopened_at: task.reopened_at,
                })
                .collect(),
        },
    }
}

#[cfg(test)]
mod tests {
    use kangentic_shared_types::{Number, OrUnknown, WorkflowState};
    use kangentic_workflows::engine_app::TaskKey;

    use super::*;

    fn waiting(task_id: &str) -> CoreTask {
        CoreTask {
            project_id: "project".to_owned(),
            task_id: task_id.to_owned(),
            display_id: Number::new(1.0),
            place: CorePlace::Todo,
            todo_position: Number::new(0.0),
            start_column_id: Some("column".to_owned()),
            start_takes_slot: true,
            archived_at: None,
        }
    }

    fn running(state: OrUnknown<WorkflowState>) -> CoreWorkflow {
        CoreWorkflow {
            workflow_id: "workflow".to_owned(),
            home_project_id: "project".to_owned(),
            state,
            started_at: None,
            tasks: vec![waiting("first"), waiting("second")],
            links: vec![CoreLink {
                blocker_project_id: "project".to_owned(),
                blocker_task_id: "first".to_owned(),
                blocked_project_id: "project".to_owned(),
                blocked_task_id: "second".to_owned(),
            }],
            gone_links: Vec::new(),
            reopened_tasks: None,
        }
    }

    fn started(
        workflow: CoreWorkflow,
        free_slots: f64,
        in_flight: &HashSet<TaskKey>,
        room: &mut ColumnRoom<'_>,
    ) -> Result<Vec<String>, WorkflowError> {
        let input = PassInput {
            workflows: &[workflow],
            free_slots,
            in_flight,
        };
        let starts = plan_pass(input, room)?
            .into_iter()
            .map(|intent| match intent {
                CoreIntent::Start(start) => start.task_id,
                other => panic!("{other:?}"),
            });
        Ok(starts.collect())
    }

    /// The rules have their own recordings. This is what the two crates tell each other.
    #[test]
    fn a_pass_takes_the_slots_the_starts_under_way_and_the_columns() {
        let known = || running(OrUnknown::Known(WorkflowState::Running));
        let none = HashSet::new();
        let mut free = |_: &str, _: &str| Ok(f64::INFINITY);
        assert_eq!(started(known(), 5.0, &none, &mut free).unwrap(), ["first"]);
        assert!(started(known(), -1.0, &none, &mut free).unwrap().is_empty());
        let under_way = HashSet::from([TaskKey {
            project_id: "project".to_owned(),
            task_id: "first".to_owned(),
        }]);
        assert!(
            started(known(), 5.0, &under_way, &mut free)
                .unwrap()
                .is_empty()
        );
        let mut asked = Vec::new();
        let mut full = |project: &str, column: &str| {
            asked.push(format!("{project}/{column}"));
            Ok(0.0)
        };
        assert!(started(known(), 5.0, &none, &mut full).unwrap().is_empty());
        assert_eq!(asked, ["project/column"]);
        let mut unread = |_: &str, _: &str| Err(WorkflowError::App("no database".into()));
        let failed = started(known(), 5.0, &none, &mut unread).unwrap_err();
        assert_eq!(failed.to_string(), "no database");
        let newer = running(OrUnknown::Unknown("later".into()));
        assert!(started(newer, 5.0, &none, &mut free).unwrap().is_empty());
    }
}
