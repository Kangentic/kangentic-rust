//! A finished turn, and the help for a task that stopped, against `fixtures/record/{step,recovery,hang}.ts`.

use std::collections::HashMap;

use futures_util::FutureExt;
use kangentic_shared_types::{ActivityState, Number, SessionResumer};
use serde::Deserialize;
use serde_json::{Value, json};

use super::app::{TestApp, Values, replay};
use super::cases;
use crate::turn::turn_app::EndedTaskTurn;
use crate::{
    HeldMoveKind, LandedSibling, NudgeInput, OpenShellFact, RecoveryTarget, RecoveryVerdict,
    ReleasedMove, RowConditionAnswer, RowMove, StepInput, StepOutcome, StepPlace, WorkflowBlocker,
    WorkflowError, WorkflowStepResult, WorkflowStepVerdict, nudge_message,
};

type Answer = Result<Value, WorkflowError>;

const EXECUTING: &str = "00000000-0000-4000-8000-000000000003";

const VERDICTS: [WorkflowStepVerdict; 8] = [
    WorkflowStepVerdict::Done,
    WorkflowStepVerdict::MoveFailed,
    WorkflowStepVerdict::Working,
    WorkflowStepVerdict::Stopped,
    WorkflowStepVerdict::Waiting,
    WorkflowStepVerdict::CheckFailed,
    WorkflowStepVerdict::HumanGate,
    WorkflowStepVerdict::MoveHeld,
];

fn blockers(names: &[String]) -> Vec<WorkflowBlocker> {
    let known = [WorkflowBlocker::Resource, WorkflowBlocker::MainFailsToo];
    let find = |name: &String| known.into_iter().find(|blocker| blocker.as_str() == name);
    names.iter().map(|name| find(name).unwrap()).collect()
}

fn names_of(blockers: &[WorkflowBlocker]) -> Vec<&'static str> {
    blockers.iter().map(|blocker| blocker.as_str()).collect()
}

#[derive(Deserialize)]
struct RecordedRowAnswer {
    met: bool,
    reason: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct StepOptions {
    #[serde(deserialize_with = "present")]
    reply: Option<Option<String>>,
    column: Option<String>,
    serial: Option<f64>,
    accept_held: bool,
    release: Option<String>,
    rows: Option<HashMap<String, RecordedRowAnswer>>,
}

/// Tells `null` from a missing member.
fn present<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<String>>, D::Error> {
    Deserialize::deserialize(deserializer).map(Some)
}

pub(super) fn step(app: &TestApp, method: &str, values: &Values<'_>) -> Answer {
    let workflows = &app.workflows;
    match method {
        "applies" => {
            let project_id = values.text(0);
            let task = app.task(&project_id, &values.text(1));
            return Ok(json!(workflows.step_applies(&task, &project_id)));
        }
        "held" => return Ok(json!(workflows.held_move_reason(&values.text(0)))),
        _ => {}
    }
    let options = values.get::<Option<StepOptions>>(0).unwrap_or_default();
    let log = app.noter();
    let signal = app.new_signal();
    let turn = EndedTaskTurn {
        session_id: "s".to_owned(),
        task_id: "t".to_owned(),
        project_id: "a".to_owned(),
        agent_session_id: None,
        isolated_swimlane_id: None,
        turn_started_at: None,
        work_serial: options.serial.unwrap_or(3.0),
        transcript_anchor: None,
    };
    let rows = options.rows.map(|rows| {
        let answers = rows.into_iter().map(|(id, answer)| {
            let RecordedRowAnswer { met, reason } = answer;
            (id, RowConditionAnswer { met, reason })
        });
        answers.collect::<HashMap<_, _>>()
    });
    let agent_reply = async {
        log(json!(["read"]));
        app.meanwhile("read");
        app.fail_if_told("read")?;
        Ok(options
            .reply
            .unwrap_or_else(|| Some("I am done.".to_owned())))
    };
    let judged = app.run(workflows.run_step(StepInput {
        turn: &turn,
        column_id: options.column.as_deref().unwrap_or(EXECUTING),
        signal: &signal,
        agent_reply: agent_reply.boxed_local(),
        accept_held: options.accept_held,
        released_move: options.release.map(|release| match release.as_str() {
            "step" => ReleasedMove::Step,
            _ => ReleasedMove::NoChanges,
        }),
        row_condition_answers: rows.as_ref(),
    }))?;
    Ok(match judged {
        StepOutcome::NewerTurn => json!("newer-turn"),
        StepOutcome::Dropped => json!("dropped"),
        StepOutcome::Judged(result) => json!({
            "verdict": result.verdict.as_str(), "reason": result.reason, "workSerial": Number::from(result.work_serial),
            "firstThisVisit": result.first_this_visit, "blockers": names_of(&result.blockers),
            "heldMoveTo": result.held_move_to, "heldNoChanges": result.held_no_changes, "finalLine": result.final_line,
        }),
    })
}

#[test]
fn a_finished_turn_is_judged_when_it_is_a_running_step() {
    replay("step-who", step);
}

#[test]
fn an_agent_says_that_it_needs_the_owner_or_changed_nothing() {
    replay("step-lines", step);
}

#[test]
fn a_task_moves_on_when_its_step_is_done() {
    replay("step-moves", step);
}

#[test]
fn the_rows_of_a_column_say_when_a_task_leaves_it() {
    replay("step-exits", step);
}

#[test]
fn a_step_that_is_not_done_says_why() {
    replay("step-later", step);
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct RecordedTarget {
    project_id: Option<String>,
    task_id: Option<String>,
    session_id: Option<String>,
    column_id: Option<String>,
}

pub(super) fn target(recorded: Option<RecordedTarget>) -> RecoveryTarget {
    let recorded = recorded.unwrap_or_default();
    let or = |given: Option<String>, usual: &str| given.unwrap_or_else(|| usual.to_owned());
    RecoveryTarget {
        place: StepPlace {
            project_id: or(recorded.project_id, "a"),
            task_id: or(recorded.task_id, "t"),
            column_id: or(recorded.column_id, EXECUTING),
            workflow_id: "w".to_owned(),
        },
        session_id: or(recorded.session_id, "s"),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordedResult {
    verdict: String,
    reason: Option<String>,
    work_serial: Option<f64>,
    first_this_visit: Option<bool>,
    #[serde(default)]
    blockers: Vec<String>,
    held_move_to: Option<String>,
    #[serde(default)]
    held_no_changes: bool,
    final_line: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct VerdictOptions {
    target: Option<RecordedTarget>,
    started_at: Option<f64>,
    resumed_by: Option<SessionResumer>,
}

fn verdict_json(verdict: &RecoveryVerdict) -> Value {
    json!({
        "workSerial": Number::from(verdict.work_serial), "verdict": verdict.verdict.as_str(), "reason": verdict.reason,
        "blockers": names_of(&verdict.blockers), "finalLine": verdict.final_line,
    })
}

fn number(value: Option<f64>) -> Option<Number> {
    value.map(Number::from)
}

fn entry(app: &TestApp, task_id: &str) -> Value {
    let recovery = app.workflows.recovery();
    let held = recovery.held_move(task_id).map(|held| {
        let kind = match held.kind {
            HeldMoveKind::Step => "step",
            HeldMoveKind::NoChanges => "no-changes",
            HeldMoveKind::Row => "row",
        };
        json!({
            "columnId": held.column_id, "sessionId": held.session_id, "kind": kind, "rowId": held.row_id,
            "targetName": held.target_name,
        })
    });
    let entry = recovery.entry(task_id).map(|entry| {
        let entry = entry.borrow();
        json!({
            "projectId": entry.project_id, "taskId": entry.task_id, "workflowId": entry.workflow_id,
            "columnId": entry.column_id, "sessionId": entry.session_id, "attemptIndex": entry.attempt_index,
            "countedNudges": entry.counted_nudges, "countedSinceNotice": entry.counted_since_notice,
            "noticeSent": entry.notice_sent, "startedAt": Number::from(entry.started_at),
            "workingWait": entry.working_wait, "holdUntil": number(entry.hold_until),
            "verdict": entry.verdict.as_ref().map(verdict_json),
            "pendingNudge": entry.pending_nudge.as_ref().map(|nudge| json!({ "rowId": nudge.row_id })),
            "lastTurnFromNudge": entry.last_turn_from_nudge, "restartedAt": number(entry.restarted_at),
            "memoryHoldNoted": entry.memory_hold_noted, "siblingsToldThrough": number(entry.siblings_told_through),
            "timer": entry.timer.is_some(), "inFlight": entry.in_flight,
        })
    });
    json!({ "entry": entry, "held": held })
}

fn take_verdict(app: &TestApp, values: &Values<'_>) {
    let recorded: RecordedResult = values.get(0);
    let options = values.get::<Option<VerdictOptions>>(1).unwrap_or_default();
    let verdict = VERDICTS
        .into_iter()
        .find(|verdict| verdict.as_str() == recorded.verdict);
    let result = WorkflowStepResult {
        verdict: verdict.unwrap(),
        reason: recorded.reason,
        work_serial: recorded.work_serial.unwrap_or(3.0),
        first_this_visit: recorded.first_this_visit,
        blockers: blockers(&recorded.blockers),
        held_move_to: recorded.held_move_to,
        held_no_changes: recorded.held_no_changes,
        final_line: recorded.final_line,
    };
    let target = target(options.target);
    app.workflows
        .after_step(&target, &result, options.started_at, options.resumed_by);
}

fn sample_memory(app: &TestApp, values: &Values<'_>) -> Value {
    const GIGABYTE: f64 = 1024.0 * 1024.0 * 1024.0;
    let sample = json!({
        "ts": "t", "platform": "win32", "commitLimitBytes": 64.0 * GIGABYTE,
        "commitRemainingBytes": values.get::<f64>(0) * GIGABYTE, "physicalTotalBytes": 32.0 * GIGABYTE,
        "physicalFreeBytes": GIGABYTE, "physicalAvailableBytes": null, "swapTotalBytes": null, "swapFreeBytes": null,
        "macPressureLevel": null, "macFreePercent": null,
    });
    app.workflows
        .note_memory_sample(&serde_json::from_value(sample).unwrap());
    let reading = app.workflows.memory_reading();
    json!({ "low": reading.low, "freeBytes": reading.free_bytes })
}

fn recover(app: &TestApp, method: &str, values: &Values<'_>) -> Answer {
    let workflows = &app.workflows;
    match method {
        "verdict" => take_verdict(app, values),
        "holdRow" => {
            let row_move = RowMove {
                row_id: "row".to_owned(),
                target_name: values.get(0),
                work_serial: 3.0,
            };
            workflows.hold_row_move(&target(values.get(1)), row_move);
        }
        "resume" => workflows.resume_recovery(&target(values.get(1)), values.get(0)),
        "idle" => workflows.arm_recovery_on_idle(&values.text(0)),
        "drained" => workflows.note_held_turn_drained(&target(values.get(0))),
        "repeats" => {
            let line = values.get::<Option<String>>(2);
            let repeats = workflows.repeats_working_verdict(
                &values.text(0),
                &values.text(1),
                line.as_deref(),
            );
            return Ok(json!(repeats));
        }
        "turnEnded" => workflows.note_recovery_turn_ended(&values.text(0)),
        "turnFailed" => workflows.note_recovery_turn_failed(&values.text(0)),
        "startOver" => {
            let detail = values.get::<Option<String>>(1);
            workflows.start_recovery_over(&target(None).place, values.get(0), detail.as_deref());
        }
        "stall" => workflows.announce_stall(&target(values.get(0)).place, "it stopped.", 2),
        "forget" => workflows.recovery().forget(&values.text(0)),
        "thinking" => {
            let activity: ActivityState = values.get(1);
            workflows.note_session_activity(&values.text(0), activity);
        }
        "memory" => return Ok(sample_memory(app, values)),
        "noRunner" => workflows.set_attempt_runner(None),
        "entry" => {
            let task_id = values.get::<Option<String>>(0);
            return Ok(entry(app, task_id.as_deref().unwrap_or("t")));
        }
        _ => panic!("no method {method}"),
    }
    Ok(Value::Null)
}

#[test]
fn a_stopped_task_is_helped_on_a_schedule() {
    replay("recovery-schedule", recover);
}

#[test]
fn each_verdict_says_what_comes_next() {
    replay("recovery-verdicts", recover);
}

#[test]
fn an_attempt_judges_the_turn_again() {
    replay("recovery-attempts", recover);
}

#[test]
fn an_attempt_waits_for_the_user_and_for_memory() {
    replay("recovery-held-off", recover);
}

#[test]
fn a_nudge_goes_in_or_says_why_it_did_not() {
    replay("recovery-delivery", recover);
}

#[test]
fn a_recovery_goes_on_after_a_restart() {
    replay("recovery-again", recover);
}

/// What only the newer recordings have: a session that waits at its limit, and in an entry since when it does.
fn recover_at_limit(app: &TestApp, method: &str, values: &Values<'_>) -> Answer {
    if method == "limits" {
        app.know_limit_waits();
        return Ok(Value::Null);
    }
    let mut answer = recover(app, method, values)?;
    if method == "entry"
        && let Some(entry) = app.workflows.recovery().entry("t")
    {
        answer["entry"]["limitHeldAt"] = json!(number(entry.borrow().limit_held_at));
    }
    Ok(answer)
}

#[test]
fn an_agent_at_its_usage_limit_is_left_alone_until_the_wait_ends() {
    replay("newer/recovery-at-limit", recover_at_limit);
}

#[test]
fn a_resume_starts_the_day_over_and_keeps_the_nudges() {
    replay("newer/recovery-resumed", recover_at_limit);
}

#[test]
fn an_agent_at_its_usage_limit_does_not_hang() {
    replay_hangs("newer/hangs-at-limit");
}

#[test]
pub(super) fn an_agent_that_hangs_is_interrupted() {
    replay_hangs("hangs");
}

fn replay_hangs(fixture: &str) {
    replay(fixture, |app, method, _| {
        let workflows = &app.workflows;
        match method {
            "limits" => app.know_limit_waits(),
            "start" => workflows.start_hang_check(),
            "stop" => workflows.stop_hang_check(),
            "check" => app.run(workflows.check_for_hung_turns()),
            "checkTwice" => {
                let both = futures_util::future::join(
                    workflows.check_for_hung_turns(),
                    workflows.check_for_hung_turns(),
                );
                app.run(both);
            }
            _ => panic!("no method {method}"),
        }
        Ok(Value::Null)
    });
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordedNudge {
    column_name: String,
    reason: Option<String>,
    left_running: bool,
    blockers: Vec<String>,
    restarted: bool,
    memory: RecordedMemory,
    landed_siblings: Vec<RecordedSibling>,
    base_branch: String,
    #[serde(default)]
    open_shells: Vec<RecordedShell>,
    can_mark_services: bool,
    held_move: Option<RecordedHeldMove>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordedMemory {
    low: bool,
    free_bytes: Option<Number>,
}

#[derive(Deserialize)]
struct RecordedSibling {
    number: f64,
    title: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordedShell {
    id: String,
    command: Option<String>,
    age_ms: f64,
    output_bytes: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordedHeldMove {
    target_name: Option<String>,
}

#[test]
fn a_nudge_says_what_keeps_the_step_open() {
    for case in cases("nudge") {
        let recorded: RecordedNudge = case.argument(0);
        let siblings = recorded.landed_siblings.into_iter();
        let shells = recorded.open_shells.into_iter();
        let message = nudge_message(&NudgeInput {
            column_name: recorded.column_name,
            reason: recorded.reason,
            left_running: recorded.left_running,
            blockers: blockers(&recorded.blockers),
            restarted: recorded.restarted,
            memory: crate::GateMemoryReading {
                low: recorded.memory.low,
                free_bytes: recorded.memory.free_bytes,
            },
            landed_siblings: siblings
                .map(|RecordedSibling { number, title }| LandedSibling { number, title })
                .collect(),
            base_branch: recorded.base_branch,
            open_shells: shells
                .map(|shell| OpenShellFact {
                    id: shell.id,
                    command: shell.command,
                    age_ms: shell.age_ms,
                    output_bytes: shell.output_bytes,
                })
                .collect(),
            can_mark_services: recorded.can_mark_services,
            holds_move: recorded.held_move.is_some(),
            held_move_to: recorded.held_move.and_then(|held| held.target_name),
        });
        case.assert_returns(&message);
    }
}
