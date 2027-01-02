//! Workflows in a project with two boards, against `fixtures/newer/record.ts`. Both boards have columns of the same names,
//! so whatever forgets the board finds the column of the other one.

use serde_json::{Value, json};

use super::app::{TestApp, Values, replay};
use super::{agent, engine, screens, service, small, turns};
use crate::{
    WorkflowError, describe_plan_approval_for_reply, describe_routes_for_reply, format_workflow,
    remap_route_to_board, restore_route_after_rollback,
};

type Answer = Result<Value, WorkflowError>;

#[test]
fn a_planned_task_is_made_on_its_board_and_stays_there() {
    replay(
        "newer/plans-on-boards",
        |app, method, values| match method {
            "save" | "models" => service::plans(app, method, values),
            "start" | "resets" => service::starts(app, method, values),
            _ => service::members(app, method, values),
        },
    );
}

#[test]
fn a_person_plans_tasks_on_either_board() {
    replay("newer/screens-on-boards", screens::answer);
}

#[test]
fn an_agent_reads_which_board_a_task_is_on() {
    replay("newer/told-on-boards", |app, method, values| {
        if method != "words" {
            return agent::told(app, method, values);
        }
        let view = app.workflows.read_workflow("a", &values.text(0))?;
        let is_draft = view.workflow.state == kangentic_shared_types::WorkflowState::Draft;
        Ok(json!([
            format_workflow(&view, None),
            describe_plan_approval_for_reply(&view),
            describe_routes_for_reply(&view.tasks, is_draft, &[]),
        ]))
    });
}

fn remap(app: &TestApp, values: &Values<'_>) -> Answer {
    let (task_id, to) = (values.text(0), values.text(1));
    let has_failed = values.get::<Option<bool>>(2).unwrap_or_default();
    let (task, columns) = (app.task("a", &task_id), app.workflows.safe_columns("a"));
    app.with_tasks("a", |tasks| {
        remap_route_to_board(tasks, &task, &columns, &to)?;
        if has_failed {
            restore_route_after_rollback(tasks, &task, &columns, &to)?;
        }
        Ok(Value::Null)
    })
}

#[test]
fn a_route_follows_its_task_to_another_board_and_a_wait_holds_it() {
    replay("newer/moves-across-boards", |app, method, values| {
        match method {
            "remap" => return remap(app, values),
            "setPlanApproval" => return small::set_plan_approval(app, method, values),
            _ => {}
        }
        small::home(app, method, values)
            .or_else(|| small::lock(app, method, values))
            .unwrap_or_else(|| small::facts(app, method, values))
    });
}

#[test]
fn a_pass_starts_and_ends_tasks_on_their_own_board() {
    replay("newer/engine-on-boards", engine::answer);
}

#[test]
fn a_finished_step_goes_to_the_next_column_of_its_own_board() {
    replay("newer/steps-on-boards", turns::step);
}
