//! What the screens of a workflow show and change, against `fixtures/record/screens.ts`.

use kangentic_shared_types::{PlanApproval, WorkflowCanvasPosition, WorkflowDraftLink};
use serde_json::{Value, json};

use super::app::{TestApp, Values, replay};
use crate::{TaskOnBoard, WorkflowError};

pub(super) fn answer(
    app: &TestApp,
    method: &str,
    values: &Values<'_>,
) -> Result<Value, WorkflowError> {
    let workflows = &app.workflows;
    let id = || values.text(0);
    let key = || values.text(1);
    match method {
        "detail" => return Ok(json!(workflows.read_workflow_detail("a", &id())?)),
        "summaries" => return Ok(json!(workflows.list_workflow_summaries(&id())?)),
        "all" => return Ok(json!(workflows.list_all_workflow_summaries()?)),
        "supersessions" => return Ok(json!(workflows.list_workflow_supersessions(&id())?)),
        "make" => {
            let task_id: Option<String> = values.get(0);
            let made = workflows.create_workflow_for_view("a", task_id.as_deref())?;
            return Ok(json!({
                "id": made.id, "title": made.title, "state": made.state, "revision": made.revision,
            }));
        }
        "add" => return Ok(json!(workflows.add_view_task("a", &id(), values.get(1))?)),
        "candidates" => return Ok(json!(workflows.list_join_candidates("a", &id(), &key())?)),
        "update" => workflows.update_planned_task("a", &id(), &key(), values.get(2))?,
        "remove" => workflows.remove_view_task("a", &id(), &key())?,
        "link" => {
            let link = WorkflowDraftLink {
                blocker: key(),
                blocked: values.text(2),
            };
            workflows.set_view_link("a", &id(), &link, values.get(3))?;
        }
        "card" => {
            let (project_id, task_id) = (values.text(2), values.text(3));
            let card = TaskOnBoard {
                project_id: &project_id,
                task_id: &task_id,
            };
            workflows.add_card_blocker("a", &id(), &key(), card)?;
        }
        "route" => workflows.set_view_route("a", &id(), &key(), &values.get::<Vec<String>>(2))?,
        "wait" => {
            // What is no list of texts reaches the port as none.
            let columns: Option<Vec<String>> = serde_json::from_value(values.get(2)).ok();
            workflows.set_view_wait("a", &id(), &key(), columns.as_deref())?;
        }
        "approval" => {
            let approval: Option<PlanApproval> = values.get(2);
            workflows.set_view_plan_approval("a", &id(), &key(), approval)?;
        }
        "positions" => {
            let positions: Option<Vec<WorkflowCanvasPosition>> = values.get(1);
            workflows.set_view_positions("a", &id(), positions.as_deref())?;
        }
        _ => panic!("no method {method}"),
    }
    Ok(Value::Null)
}

#[test]
fn a_workflow_shows_its_tasks_their_steps_and_links() {
    replay("newer/screen-details", answer);
}

#[test]
fn a_summary_counts_what_waits_runs_and_stopped() {
    replay("screen-summaries", answer);
}

#[test]
fn a_person_adds_changes_and_removes_tasks() {
    replay("screen-tasks", answer);
}

#[test]
fn a_person_links_tasks_and_takes_cards_in() {
    replay("newer/screen-links", answer);
}

#[test]
fn a_person_chooses_the_steps_waits_and_places_of_a_task() {
    replay("newer/screen-steps", answer);
}
