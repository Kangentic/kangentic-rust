//! Recovery of a stopped task when the board cannot be read. It says so, and asks the agent nothing.

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{events, logged, reports};
use crate::WorkflowStepVerdict;
use crate::recovery::RowMove;
use crate::tests::app::{TestApp, with_world};
use crate::tests::turns::target;
use crate::turn::step::WorkflowStepResult;

/// A session of task `t` of project `a`.
fn session() -> Value {
    json!({
        "id": "s", "taskId": "t", "projectId": "a", "pid": 1, "status": "running", "shell": "sh",
        "cwd": "/a", "startedAt": "t", "exitCode": null, "resuming": false, "agentSessionId": "talk",
    })
}

fn stopped() -> WorkflowStepResult {
    WorkflowStepResult {
        verdict: WorkflowStepVerdict::Stopped,
        reason: None,
        work_serial: 1.0,
        first_this_visit: None,
        blockers: Vec::new(),
        held_move_to: None,
        held_no_changes: false,
        final_line: None,
    }
}

#[test]
fn a_history_that_cannot_be_read_is_reported_with_the_task_it_stopped_the_help_for() {
    with_world(json!({}), |app| {
        app.fake
            .open("a")
            .execute_batch("DROP TABLE task_moves")
            .unwrap();
        logged(|lines| {
            let task = target(None);
            app.workflows.after_step(&task, &stopped(), Some(1.0), None);
            app.workflows.resume_recovery(&task, None);
            let held = RowMove {
                row_id: "r".to_owned(),
                target_name: None,
                work_serial: 1.0,
            };
            app.workflows.hold_row_move(&task, held);

            let asked = events(app);
            for stage in ["recovery_verdict", "recovery_resume", "recovery_hold_move"] {
                assert_eq!(reports(&asked, stage), 1, "{stage}: {asked:?}");
            }
            for line in [
                "Recovery could not take task t's step verdict: ",
                "Could not resume task t's recovery: ",
                "Could not hold task t's move: ",
            ] {
                assert_eq!(lines.count(line), 1, "{line}");
            }
        });
        assert!(app.workflows.recovery().entry("t").is_none());
    });
}

#[test]
fn a_wait_at_the_limit_that_the_computer_slept_through_does_not_count() {
    let world = json!({
        "sessions": [session()], "activity": { "s": "idle" }, "turns": { "workSerials": { "s": 1 }, "waitsAtLimit": ["s"] },
        "rows": { "a": [
            "INSERT INTO workflows (id, title, state, created_at) VALUES ('w', 'W', 'running', 't')",
            "INSERT INTO tasks (id, title, display_id, swimlane_id, position, created_at, updated_at, workflow_id, session_id)
             VALUES ('t', 'T', 1, '00000000-0000-4000-8000-000000000003', 0, 't', 't', 'w', 's')",
        ] },
    });
    with_world(world, |app| {
        app.know_limit_waits();
        app.workflows
            .after_step(&target(None), &stopped(), None, None);
        app.tick(5.0 * 60_000.0);
        app.settle();
        let held = app.workflows.recovery().entry("t").unwrap();
        let (began, held_at) = (held.borrow().started_at, held.borrow().limit_held_at);

        // The clock moves and no timer runs. Then the turn of the agent ends first.
        let slept = 30.0 * 60.0 * 60_000.0;
        app.clock.0.set(app.clock.0.get() + slept);
        app.fake.set(&json!({ "waitsAtLimit": [] }));
        app.workflows
            .after_step(&target(None), &stopped(), None, None);

        let goes_on = app.workflows.recovery().entry("t").unwrap();
        assert_eq!(held_at, Some(app.clock.0.get() - slept));
        #[expect(clippy::float_cmp, reason = "whole milliseconds")]
        {
            assert_eq!(goes_on.borrow().started_at, began + slept);
        }
        assert_eq!(goes_on.borrow().limit_held_at, None);
        assert!(!events(app).iter().any(|event| event[0] == "desktop"));
    });
}

#[test]
fn an_idle_agent_whose_task_cannot_be_read_is_reported_and_a_closed_project_is_not() {
    with_world(json!({ "sessions": [session()] }), |app| {
        app.fake.set(&json!({ "closed": ["a"] }));
        app.workflows.arm_recovery_on_idle("s");
        assert_eq!(events(app), Vec::<Value>::new());

        app.fake.set(&json!({ "closed": [] }));
        app.fake
            .open("a")
            .execute_batch("DROP TABLE tasks")
            .unwrap();
        logged(|lines| {
            app.workflows.arm_recovery_on_idle("s");
            assert_eq!(lines.count("Could not arm recovery for session s: "), 1);
        });
        assert_eq!(reports(&events(app), "recovery_arm"), 1);
    });
}

#[test]
fn an_attempt_for_a_task_that_waits_for_none_does_nothing() {
    with_world(json!({}), |app| {
        let signal = CancellationToken::new();
        app.run(app.workflows.run_recovery_attempt("nobody", &signal));
        app.workflows.note_recovery_attempt_dropped("nobody");
        assert_eq!(events(app), Vec::<Value>::new());
    });
}

const EXECUTING: &str = "00000000-0000-4000-8000-000000000003";

/// Task `t` of the running workflow `w`, in the column where its step runs, with the agent of `session`.
fn stopped_task(turns: &Value) -> Value {
    let workflow = "INSERT INTO workflows (id, title, state, created_at) VALUES ('w', 'Workflow w', 'running', 't')";
    let task = format!(
        "INSERT INTO tasks (id, title, display_id, swimlane_id, position, created_at, updated_at, workflow_id, session_id, agent) \
         VALUES ('t', 'Task t', 320, '{EXECUTING}', 0, 't', 't', 'w', 's', 'planner')"
    );
    let mut turns = turns.clone();
    turns["workSerials"] = json!({ "s": 3 });
    json!({
        "sessions": [session()], "activity": { "s": "idle" }, "turns": turns,
        "rows": { "a": [workflow, task] },
    })
}

/// A background command of the agent that does not end by itself.
fn open_command() -> Value {
    json!({ "s": {
        "toolCalls": [], "backgroundSubagents": [],
        "backgroundShells": [{ "id": "sh-1", "command": null, "since": 1_798_016_887_654.0_f64 }],
    } })
}

fn working() -> WorkflowStepResult {
    WorkflowStepResult {
        verdict: WorkflowStepVerdict::Working,
        work_serial: 3.0,
        ..stopped()
    }
}

/// The attempts counted for task `t`, and whether another look is planned.
fn planned(app: &TestApp) -> Option<(usize, bool)> {
    let entry = app.workflows.recovery().entry("t")?;
    let entry = entry.borrow();
    Some((entry.attempt_index, entry.timer.is_some()))
}

/// Lets the time of an attempt come.
fn wait(app: &TestApp, minutes: f64) {
    app.tick(minutes * 60_000.0);
    app.settle();
}

fn count_of(app: &TestApp, sql: &str) -> i64 {
    let database = app.fake.open("a");
    database.query_row(sql, [], |row| row.get(0)).unwrap()
}

#[test]
fn a_project_that_closes_while_a_nudge_is_written_gets_nothing_typed_and_is_tried_later() {
    let mut world = stopped_task(&json!({ "openWork": open_command() }));
    world["during"] = json!({ "output": [["set", { "closed": ["a"] }]] });
    with_world(world, |app| {
        app.workflows
            .after_step(&target(None), &working(), None, None);
        events(app);
        logged(|lines| {
            wait(app, 60.0);
            let line = "Could not read task t's workflow siblings: ";
            assert_eq!(lines.count(line), 1);
        });
        let asked = events(app);
        assert!(asked.iter().all(|event| event[0] != "deliver"), "{asked:?}");
        assert_eq!(reports(&asked, "siblings_read"), 1);
        assert_eq!(planned(app), Some((1, true)));
    });
}

#[test]
fn a_wait_that_ran_out_starts_again_after_the_agent_was_asked_to_go_on() {
    let world = stopped_task(&json!({ "openWork": open_command() }));
    with_world(world, |app| {
        app.workflows
            .after_step(&target(None), &working(), None, None);
        wait(app, 60.0);
        let asked = events(app);
        assert_eq!(
            asked.iter().filter(|event| event[0] == "deliver").count(),
            1
        );

        // The nudge began no turn, and the command still runs.
        wait(app, 15.0);
        let asked = events(app);
        assert!(asked.iter().all(|event| event[0] != "deliver"), "{asked:?}");
        let entry = app.workflows.recovery().entry("t").unwrap();
        assert!(entry.borrow().working_wait);
        assert_eq!(planned(app), Some((1, true)));
    });
}

#[test]
fn an_attempt_that_cannot_read_the_task_is_reported_and_comes_again() {
    with_world(stopped_task(&json!({})), |app| {
        app.workflows
            .after_step(&target(None), &stopped(), None, None);
        app.fake
            .open("a")
            .execute_batch("DROP TABLE tasks")
            .unwrap();
        events(app);
        logged(|lines| {
            wait(app, 5.0);
            assert_eq!(lines.count("A recovery attempt for task t failed: "), 1);
        });
        assert_eq!(reports(&events(app), "recovery_attempt"), 1);
        assert_eq!(planned(app), Some((1, true)));
    });
}

#[test]
fn an_attempt_for_a_project_that_was_closed_since_ends_the_help_quietly() {
    with_world(stopped_task(&json!({})), |app| {
        app.workflows
            .after_step(&target(None), &stopped(), None, None);
        app.fake.set(&json!({ "closed": ["a"] }));
        events(app);
        wait(app, 5.0);
        assert_eq!(events(app), vec![json!(["attempt", "a", "t", "s"])]);
        assert_eq!(planned(app), None);
    });
}

#[test]
fn a_task_that_stops_for_the_first_time_does_not_start_over() {
    with_world(stopped_task(&json!({})), |app| {
        app.workflows
            .after_step(&target(None), &stopped(), Some(1.0), None);
        let started_over = count_of(
            app,
            "SELECT COUNT(*) FROM automation_runs WHERE type = 'workflow_recovery_start'",
        );
        assert_eq!(started_over, 0);
        assert_eq!(planned(app), Some((0, true)));
    });
}

#[test]
fn a_record_of_earlier_attempts_that_cannot_be_read_is_reported_and_no_attempt_is_planned() {
    with_world(stopped_task(&json!({})), |app| {
        // The moves can still be read. Only the count of what was tried cannot.
        app.fake
            .open("a")
            .execute_batch("ALTER TABLE automation_runs RENAME COLUMN attempts TO tries")
            .unwrap();
        // Once for a turn whose start is known, and once for one whose start is not.
        for started in [Some(1.0), None] {
            app.workflows
                .after_step(&target(None), &stopped(), started, None);
            assert_eq!(reports(&events(app), "recovery_verdict"), 1, "{started:?}");
            assert_eq!(planned(app), None);
        }
    });
}

#[test]
fn an_idle_agent_of_a_task_whose_column_is_gone_is_left_alone() {
    with_world(stopped_task(&json!({})), |app| {
        app.workflows.arm_recovery_on_idle("s");
        assert_eq!(planned(app), Some((0, true)));
        app.workflows.recovery().forget("t");

        app.fake
            .open("a")
            .execute_batch("PRAGMA foreign_keys = OFF; UPDATE tasks SET swimlane_id = 'gone'")
            .unwrap();
        events(app);
        app.workflows.arm_recovery_on_idle("s");
        assert_eq!(planned(app), None);
        assert_eq!(events(app), Vec::<Value>::new());
    });
}

#[test]
fn a_task_that_stalled_is_named_in_the_log_with_why() {
    with_world(stopped_task(&json!({})), |app| {
        logged(|lines| {
            app.workflows
                .announce_stall(&target(None).place, "it stopped.", 4);
            assert_eq!(lines.count("Task t stalled: it stopped."), 1);
        });
    });
}
