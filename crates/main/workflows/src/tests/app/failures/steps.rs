//! What the check of a finished step does with the rows of its column, and when something fails in it.

use futures_util::FutureExt;
use serde_json::{Value, json};

use super::{TASK, events, logged, member, workflow};
use crate::tests::app::{TestApp, with_world};
use crate::turn::turn_app::EndedTaskTurn;
use crate::{StepInput, StepOutcome, WorkflowStepVerdict};

const EXECUTING: &str = "00000000-0000-4000-8000-000000000003";

/// A row that moves the task on at a turn end, once its Condition holds.
fn gate(id: &str, position: u32) -> String {
    format!(
        "INSERT INTO column_automations (id, swimlane_id, name, type, trigger, position, config_json, created_at, updated_at, condition, final_line, text_match_source) \
         VALUES ('{id}', '{EXECUTING}', 'Gate {id}', 'move_to_column', 'turn_end', {position}, '{{\"targetColumn\":\"Next\"}}', 't', 't', 'The tests pass', 'Ship it', 'agent')"
    )
}

/// A running task whose agent ended its third turn, and a judge that finds its step done.
fn finished(rows: &[String], turns: &Value) -> Value {
    let mut all = vec![
        workflow("running"),
        member(EXECUTING),
        "UPDATE tasks SET session_id = 's'".to_owned(),
    ];
    all.extend_from_slice(rows);
    let mut answers = json!({ "judge": [
        { "answers": { "workflow-step": { "met": true, "reason": "done" } }, "callId": null },
        { "answers": {}, "callId": null },
    ] });
    answers
        .as_object_mut()
        .unwrap()
        .extend(turns.as_object().unwrap().clone());
    json!({
        "rows": { "a": all },
        "activity": { "s": "idle" },
        "workSerials": { "s": 3 },
        "turns": answers,
    })
}

fn check(app: &TestApp, reply: &str) -> crate::error::Result<StepOutcome> {
    let turn = EndedTaskTurn {
        session_id: "s".to_owned(),
        task_id: TASK.to_owned(),
        project_id: "a".to_owned(),
        agent_session_id: None,
        isolated_swimlane_id: None,
        turn_started_at: None,
        work_serial: 3.0,
        transcript_anchor: None,
    };
    let signal = app.new_signal();
    let reply = reply.to_owned();
    app.run(app.workflows.run_step(StepInput {
        turn: &turn,
        column_id: EXECUTING,
        signal: &signal,
        agent_reply: async move { Ok(Some(reply)) }.boxed_local(),
        accept_held: false,
        released_move: None,
        row_condition_answers: None,
    }))
}

#[test]
fn a_row_whose_condition_was_never_asked_keeps_the_task_and_is_named() {
    let rows = [gate("A", 0), gate("B", 1)];
    with_world(finished(&rows, &json!({})), |app| {
        let Ok(StepOutcome::Judged(result)) = check(app, "Done.\nShip it") else {
            panic!("the turn was not judged");
        };
        assert_eq!(
            result.reason.as_deref(),
            Some(
                "the final line, \"Ship it\", moves the task on through Gate A only once its Condition is checked at a turn end"
            )
        );
        let asked = events(app);
        assert!(asked.iter().all(|event| event[0] != "move"), "{asked:?}");
    });
}

#[test]
fn a_step_whose_rows_cannot_be_checked_moves_no_task() {
    let rows = [
        gate("A", 0),
        gate("B", 1),
        "DROP TABLE automation_runs".to_owned(),
    ];
    with_world(finished(&rows, &json!({})), |app| {
        let error = check(app, "Done.\nShip it").map(|_| ()).unwrap_err();
        assert!(error.is_sqlite(), "{error}");
        let asked = events(app);
        assert!(asked.iter().all(|event| event[0] != "move"), "{asked:?}");
    });
}

#[test]
fn a_done_step_whose_move_fails_says_so_and_is_logged() {
    with_world(finished(&[], &json!({ "moveFails": "no room" })), |app| {
        logged(|lines| {
            let Ok(StepOutcome::Judged(result)) = check(app, "Done.") else {
                panic!("the turn was not judged");
            };
            assert_eq!(result.verdict, WorkflowStepVerdict::MoveFailed);
            app.settle();
            assert_eq!(lines.count("'s step was done, but its move to "), 1);
        });
    });
}

#[test]
fn the_log_names_the_agent_that_hangs_and_the_session_that_cannot_be_checked() {
    logged(|lines| {
        crate::tests::turns::an_agent_that_hangs_is_interrupted();
        assert!(lines.count("Could not check session s for a hung turn: ") > 0);
        assert!(lines.count("minutes while working; interrupted it.") > 0);
    });
}
