//! What an ended turn asks of the app's own workflows reaches them, and what they answer reaches it.

use std::future::Future;
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_shared_types::{Session, SessionResumer};
use kangentic_workflows::turn::turn_app::EndedTaskTurn;
use kangentic_workflows::{
    HeldMove, HeldMoveKind, RecoveryTarget, RecoveryVerdict, RowConditionAnswer, RowMove,
    StepOutcome, StepPlace, WorkflowStepVerdict,
};
use serde_json::json;

use super::bench::Bench;
use super::messages::World;
use super::runner;
use super::workflow_app::Boards;
use crate::conditions::condition_prompt::ConditionAnswer;
use crate::runner::abort::AbortController;
use crate::turn_end::{TurnEndWorkflow, TurnStep};
use crate::workflows::{AppWorkflow, connect_workflows, row_answers};

/// A task of a running workflow and one of a paused workflow.
fn boards() -> Boards {
    let boards = Boards::new();
    boards.sql(
        "a",
        "INSERT INTO workflows (id, title, state, created_at)
             VALUES ('running', 'r', 'running', 'w'), ('paused', 'p', 'paused', 'w');
         INSERT INTO tasks (id, title, display_id, swimlane_id, position, created_at, updated_at, workflow_id)
             SELECT 'task-r', 'Runs', 1, id, 0, '', '', 'running' FROM swimlanes LIMIT 1;
         INSERT INTO tasks (id, title, display_id, swimlane_id, position, created_at, updated_at, workflow_id)
             SELECT 'task-p', 'Waits', 2, id, 1, '', '', 'paused' FROM swimlanes LIMIT 1;",
    );
    boards
}

fn target(boards: &Boards) -> RecoveryTarget {
    RecoveryTarget {
        place: StepPlace {
            project_id: "a".to_owned(),
            task_id: "task-r".to_owned(),
            column_id: boards.task("a", "Runs").swimlane_id,
            workflow_id: "running".to_owned(),
        },
        session_id: "session".to_owned(),
    }
}

#[test]
fn a_turn_is_judged_only_where_a_workflow_runs_and_held_where_it_is_paused() {
    let boards = boards();
    let layer = AppWorkflow(Rc::clone(&boards.workflows));
    let (runs, waits) = (boards.task("a", "Runs"), boards.task("a", "Waits"));
    assert!(layer.step_applies(&runs, "a"));
    assert!(!layer.is_paused(&runs, "a"));
    assert!(!layer.step_applies(&waits, "a"));
    assert!(layer.is_paused(&waits, "a"));
}

#[test]
fn a_held_move_names_the_background_command_it_waits_for() {
    let boards = boards();
    let layer = AppWorkflow(Rc::clone(&boards.workflows));
    assert_eq!(layer.held_move_reason("session"), None);
    assert_eq!(
        layer.held_move_reason("held by bg_1").as_deref(),
        Some(
            "Held: the move waits until the agent's background command bg_1 ends. The task moves on at the agent's next turn end with none left running."
        )
    );
}

#[test]
fn a_step_hears_each_rows_answer_under_that_row() {
    let answer = |met: bool, reason: Option<&str>| ConditionAnswer {
        met,
        reason: reason.map(str::to_owned),
        call_id: Some("call".to_owned()),
    };
    let answers = IndexMap::from([
        ("clean".to_owned(), answer(false, Some("Two findings."))),
        ("built".to_owned(), answer(true, None)),
    ]);
    let taken = row_answers(answers);
    let expected = |met: bool, reason: Option<&str>| RowConditionAnswer {
        met,
        reason: reason.map(str::to_owned),
    };
    assert_eq!(taken.len(), 2);
    assert_eq!(taken["clean"], expected(false, Some("Two findings.")));
    assert_eq!(taken["built"], expected(true, None));
}

/// The step of a workflow that is paused is nobody's to judge, whatever its agent said.
#[test]
fn the_turn_of_a_running_workflow_is_judged_by_what_its_agent_said() {
    let boards = boards();
    boards.sql("a", "UPDATE tasks SET session_id = 'resting'");
    let layer = AppWorkflow(Rc::clone(&boards.workflows));
    let judged = |title: &str| {
        let task = boards.task("a", title);
        let signal = AbortController::new();
        let step = TurnStep {
            turn: EndedTaskTurn {
                session_id: "resting".to_owned(),
                task_id: task.id,
                project_id: "a".to_owned(),
                agent_session_id: None,
                isolated_swimlane_id: None,
                turn_started_at: None,
                work_serial: 1.0,
                transcript_anchor: None,
            },
            column_id: task.swimlane_id,
            signal: signal.signal().clone(),
            agent_reply: Box::pin(async { Some("Needs owner: Which color?".to_owned()) }),
            accept_held: false,
            released_move: None,
            row_condition_answers: Some(IndexMap::new()),
        };
        let mut context = Context::from_waker(Waker::noop());
        match pin!(layer.run_step(step)).poll(&mut context) {
            Poll::Ready(judged) => judged.unwrap(),
            Poll::Pending => panic!("nothing here takes time"),
        }
    };
    let StepOutcome::Judged(result) = judged("Runs") else {
        panic!("the turn was not judged");
    };
    assert_eq!(result.verdict, WorkflowStepVerdict::Waiting);
    assert_eq!(result.reason.as_deref(), Some("Which color?"));
    assert!(matches!(judged("Waits"), StepOutcome::Dropped));
}

/// The workflows plan a recovery and the passes run it.
#[test]
fn a_planned_recovery_attempt_is_run_by_the_passes() {
    let boards = boards();
    let bench = Bench::new();
    let app = runner::App::new(&bench, World::default());
    connect_workflows(&boards.workflows, &app.runner);
    let layer = AppWorkflow(Rc::clone(&boards.workflows));
    layer.resume_recovery(&target(&boards), SessionResumer::Recovery);
    boards.pass(Duration::from_secs(1));
    bench.settle();
    let told = app.inner.workflow.told.take();
    assert!(told.contains(&"attempt task-r".to_owned()), "{told:?}");
}

/// A session that the workflows find back at its prompt has its last turn looked at.
#[test]
fn a_session_that_is_caught_up_on_is_looked_at_by_the_passes() {
    let boards = boards();
    let bench = Bench::new();
    let app = runner::App::new(&bench, World::default());
    connect_workflows(&boards.workflows, &app.runner);
    let session: Session = serde_json::from_value(json!({
        "id": "resting", "taskId": "task", "projectId": "project", "pid": null,
        "status": "running", "shell": "sh", "cwd": "/", "startedAt": "t", "exitCode": null,
        "resuming": false, "agentSessionId": null,
    }))
    .unwrap();
    boards.workflows.request_catch_up(&session);
    bench.settle();
    let asked = app.inner.workflow.asked.take();
    assert!(
        asked.contains(&json!(["step_applies", "project"])),
        "{asked:?}"
    );
}

/// A move that waits for background work is kept until somebody takes it back.
#[test]
fn a_move_that_waits_is_remembered_and_forgotten_on_demand() {
    let boards = boards();
    let layer = AppWorkflow(Rc::clone(&boards.workflows));
    let target = target(&boards);
    assert!(!layer.has_recovery("task-r"));
    let row_move = RowMove {
        row_id: "row".to_owned(),
        target_name: Some("Review".to_owned()),
        work_serial: 3.0,
    };
    layer.hold_row_move(&target, row_move);
    let held = HeldMove {
        column_id: target.place.column_id.clone(),
        session_id: "session".to_owned(),
        kind: HeldMoveKind::Row,
        row_id: Some("row".to_owned()),
        target_name: Some("Review".to_owned()),
    };
    assert_eq!(layer.held_move("task-r"), Some(held.clone()));
    assert!(layer.has_recovery("task-r"));

    layer.clear_held_move("task-r");
    assert_eq!(boards.workflows.recovery().held_move("task-r"), None);
    layer.set_held_move("task-r", held.clone());
    assert_eq!(boards.workflows.recovery().held_move("task-r"), Some(held));
}

/// A card that moves is no longer the stopped task that was being helped on.
#[test]
fn a_task_that_moves_loses_its_recovery() {
    let boards = boards();
    let layer = AppWorkflow(Rc::clone(&boards.workflows));
    layer.resume_recovery(&target(&boards), SessionResumer::Recovery);
    let app = runner::App::new(&Bench::new(), World::default());
    connect_workflows(&boards.workflows, &app.runner);
    assert!(layer.has_recovery("task-r"));
    app.inner.inner.passes.supersede("task-r", false);
    assert!(!layer.has_recovery("task-r"));
}

#[test]
fn a_stopped_task_is_followed_up_through_the_workflows() {
    let boards = boards();
    let layer = AppWorkflow(Rc::clone(&boards.workflows));
    let target = target(&boards);
    let column = target.place.column_id.clone();

    layer.resume_recovery(&target, SessionResumer::Recovery);
    assert!(layer.has_recovery("task-r"));
    let entry = boards.workflows.recovery().entry("task-r").unwrap();
    let working = RecoveryVerdict {
        work_serial: 3.0,
        verdict: WorkflowStepVerdict::Working,
        reason: None,
        blockers: Vec::new(),
        final_line: Some("Still at it".to_owned()),
    };
    entry.borrow_mut().verdict = Some(working);

    // The same last line again from the same column says nothing new.
    assert!(layer.repeats_working_verdict("task-r", &column, Some("Still at it")));
    assert!(!layer.repeats_working_verdict("task-r", &column, Some("Done")));
    assert!(!layer.repeats_working_verdict("task-r", "elsewhere", Some("Still at it")));
    assert!(!layer.repeats_working_verdict("task-r", &column, None));

    // The background work ended, so the agent counts as stopped and is looked at again.
    entry.borrow_mut().timer = None;
    layer.note_held_turn_drained(&target);
    let verdict = entry.borrow().verdict.as_ref().unwrap().verdict;
    assert_eq!(verdict, WorkflowStepVerdict::Stopped);
    assert!(entry.borrow().timer.is_some());

    // An attempt that did not get to run comes again.
    entry.borrow_mut().timer = None;
    layer.note_recovery_attempt_dropped("task-r");
    assert!(entry.borrow().timer.is_some());

    // The task has no agent any more, so an attempt ends its recovery.
    entry.borrow_mut().timer = None;
    let signal = AbortController::new();
    let mut attempt = pin!(layer.run_recovery_attempt("task-r", signal.signal()));
    let mut context = Context::from_waker(Waker::noop());
    assert!(attempt.as_mut().poll(&mut context).is_ready());
    assert!(!layer.has_recovery("task-r"));
}
