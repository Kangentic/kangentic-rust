//! The engine that runs the workflows, against `fixtures/record/engine.ts`.

use kangentic_shared_types::Number;
use serde_json::{Value, json};

use super::app::{TestApp, Values, replay};
use crate::WorkflowError;

pub(super) fn answer(
    app: &TestApp,
    method: &str,
    values: &Values<'_>,
) -> Result<Value, WorkflowError> {
    let workflows = &app.workflows;
    let engine = || workflows.engine().expect("an engine");
    match method {
        "register" => {
            workflows.register_engine(app.window());
        }
        "dispose" => engine().dispose(),
        // Both events of a session do no more than this.
        "ended" => workflows.wake_engine(None),
        "wake" => workflows.wake_engine(values.get::<Option<String>>(0).as_deref()),
        "failed" => {
            let failed = engine().failed_start(&values.text(0), &values.text(1));
            return Ok(failed.map_or(
                Value::Null,
                |failed| json!({ "attempts": failed.attempts, "retryAt": Number::new(failed.retry_at) }),
            ));
        }
        "stats" => {
            let stats = engine().stats();
            return Ok(json!({
                "samples": stats.samples, "p95Ms": Number::new(stats.p95_ms), "maxMs": Number::new(stats.max_ms),
            }));
        }
        "board" => workflows.board_changed(&values.text(0), values.text(1) == "task-deleted"),
        "unlinkHome" => {
            // The original has no remover before the engine is there.
            if workflows.engine().is_some() {
                workflows.remove_home_links(&app.task(&values.text(0), &values.text(1)))?;
            }
        }
        _ => panic!("no method {method}"),
    }
    Ok(Value::Null)
}

#[test]
fn a_pass_starts_what_can_start_and_ends_what_is_done() {
    replay("engine-passes", answer);
}

#[test]
fn a_start_that_fails_is_tried_again() {
    replay("engine-starts", answer);
}

#[test]
fn a_workflow_goes_on_when_its_reopened_tasks_are_done() {
    replay("engine-resumes", answer);
}

#[test]
fn only_the_projects_that_workflows_need_are_opened() {
    replay("engine-boards", answer);
}

#[test]
fn a_hidden_board_holds_its_workflows() {
    replay("engine-hidden-boards", answer);
}

#[test]
fn a_deleted_task_reaches_the_workflows_it_was_linked_in() {
    replay("engine-notices", answer);
}
