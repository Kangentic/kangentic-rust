//! What an ended turn asks of the workflow its task is in. A recording cannot replace a workflow's step or its
//! recovery, so these have the cases of the original's own tests: `turn-end-runner-workflow-step`,
//! `turn-end-runner-resume-catch-up`, `turn-end-runner-abandoned-turn`, `turn-end-runner-recap-turn`,
//! `turn-end-runner-visit-guards`, `workflow-held-move` and `error-reporting-turn-end-workflow-behavior`. The cases
//! that those tests do not have are read from `turn-end-runner.ts` and `deliver-message.ts` themselves.

use std::rc::Rc;

use kangentic_shared_types::SessionResumer;
use kangentic_workflows::{
    HeldMove, HeldMoveKind, RecoveryTarget, ReleasedMove, RowMove, StepOutcome, StepPlace,
    WorkflowStepResult, WorkflowStepVerdict,
};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::bench::Bench;
use super::messages::World;
use super::runner::{App, resumed, turn_with};
use super::runs::query;
use super::workflow::{SeenStep, TestWorkflow};

/// When the task came to its column.
const VISIT: f64 = 1_798_016_400_000.0;

fn row(id: &str, kind: &str, line: Option<&str>, condition: Option<&str>) -> String {
    let text =
        |value: Option<&str>| value.map_or_else(|| "NULL".to_owned(), |value| format!("'{value}'"));
    format!(
        "INSERT INTO column_automations (id, swimlane_id, name, type, trigger, position, enabled, config_json, condition, final_line, created_at, updated_at)
         VALUES ('{id}', (SELECT id FROM swimlanes WHERE name = 'Code Review'), 'Row {id}', '{kind}', 'turn_end', 1, 1,
         '{{\"targetColumn\":\"Testing\"}}', {}, {}, 't', 't')",
        text(condition),
        text(line)
    )
}

fn says(texts: &[&str]) -> Value {
    let said =
        |text: &&str| json!({ "value": { "text": text, "uuid": "u", "ts": VISIT + 60_000.0 } });
    texts.iter().map(said).collect()
}

fn judged(verdict: WorkflowStepVerdict) -> StepOutcome {
    StepOutcome::Judged(WorkflowStepResult {
        verdict,
        reason: None,
        work_serial: 1.0,
        first_this_visit: None,
        blockers: Vec::new(),
        held_move_to: None,
        held_no_changes: false,
        final_line: None,
    })
}

/// A task in Code Review, in a workflow that runs, with its agent at the prompt.
struct Flow {
    bench: Rc<Bench>,
    app: App,
}

impl Flow {
    fn new(rows: &[String], replies: &Value) -> Self {
        Self::with_session(rows, replies, &json!({}))
    }

    fn with_session(rows: &[String], replies: &Value, session: &Value) -> Self {
        let mut sql: Vec<String> = [
            "PRAGMA foreign_keys = OFF",
            "INSERT INTO sessions (id, task_id, session_type, agent_session_id, command, cwd, status, started_at)
             VALUES ('session', 'task', 'claude_agent', 'conversation', 'c', '/', 'running', 't')",
            "UPDATE tasks SET swimlane_id = (SELECT id FROM swimlanes WHERE name = 'Code Review'),
             session_id = 'session', workflow_id = 'flow'",
            "INSERT INTO task_moves (id, task_id, from_swimlane_id, to_swimlane_id, origin, at)
             VALUES ('move', 'task', (SELECT id FROM swimlanes WHERE name = 'Planning'),
             (SELECT id FROM swimlanes WHERE name = 'Code Review'), 'workflow', '2026-12-23T09:00:00.000Z')",
        ]
        .map(str::to_owned)
        .into();
        sql.extend_from_slice(rows);
        let world = json!({ "sessions": { "session": session }, "sql": sql, "replies": replies });
        let world: World = serde_json::from_value(world).unwrap();
        let bench = Bench::new();
        let app = App::new(&bench, world);
        let flow = Self { bench, app };
        flow.workflow().run_for("task");
        flow
    }

    fn workflow(&self) -> &Rc<TestWorkflow> {
        &self.app.inner.workflow
    }

    fn will(&self, outcomes: impl IntoIterator<Item = StepOutcome>) {
        let outcomes = outcomes.into_iter().map(Ok);
        self.workflow().outcomes.borrow_mut().extend(outcomes);
    }

    /// Lets every wait for a quiet terminal end.
    fn settle(&self) {
        for _ in 0..4 {
            self.bench.settle();
            self.bench.tick(1_500.0);
        }
        self.bench.settle();
    }

    fn end(&self, changes: &Value) {
        let was_held = changes["heldReported"] == json!(true);
        self.app.runner.turn_ended(turn_with(changes), was_held);
        self.settle();
    }

    fn end_held(&self) {
        self.app.runner.turn_held(turn_with(&json!({})));
        self.settle();
    }

    /// The background work of a held turn ends.
    fn drain(&self) {
        self.app.activity("session", "idle");
        self.end(&json!({ "heldReported": true }));
    }

    fn resume(&self) {
        self.resume_by(SessionResumer::User);
    }

    fn resume_by(&self, resumed_by: SessionResumer) {
        self.app.runner.session_resumed(resumed(resumed_by));
        self.settle();
    }

    /// Each call that named the task, which has to be this one in its column.
    fn aimed(&self) -> Vec<(&'static str, Option<SessionResumer>)> {
        let own = RecoveryTarget {
            place: StepPlace {
                project_id: "project".to_owned(),
                task_id: "task".to_owned(),
                column_id: self.column_id("Code Review"),
                workflow_id: "flow".to_owned(),
            },
            session_id: "session".to_owned(),
        };
        let targets = self.workflow().targets.take().into_iter();
        targets
            .map(|(call, target, resumed_by)| {
                assert_eq!(target, own, "{call}");
                (call, resumed_by)
            })
            .collect()
    }

    /// The agent goes on by itself, which nobody hears of.
    fn works_on(&self, serial: f64) {
        self.begin_turn(serial);
        self.app.terminal().set("session", "activity", "thinking");
    }

    fn begin_turn(&self, serial: f64) {
        let anchor = json!({ "agentSessionId": "conversation", "byteOffset": 1_200 });
        let members = json!({ "serial": serial, "anchor": anchor });
        let members = members.as_object().unwrap().clone();
        self.app.terminal().change("session", members);
    }

    /// What was asked of one part of the app since the last look. A look forgets what the others were asked.
    fn asked(&self, part: &str) -> Vec<Value> {
        let events = self.bench.events().into_iter();
        events.filter(|event| event[0] == part).collect()
    }

    /// The groups of rows that ran since the last look.
    fn rows_run(&self) -> Vec<Value> {
        let runs = self.asked("run").into_iter();
        runs.map(|run| run[4]["ids"].clone()).collect()
    }

    fn steps(&self) -> Vec<SeenStep> {
        self.workflow().steps.take()
    }

    fn told(&self) -> Vec<String> {
        self.workflow().told.take()
    }

    fn rows(&self, sql: &str) -> Value {
        query(&self.app.inner.inner.database, sql)
    }

    fn column(&self) -> Value {
        let sql = "SELECT name FROM swimlanes WHERE id = (SELECT swimlane_id FROM tasks)";
        self.rows(sql)[0]["name"].clone()
    }

    fn column_id(&self, name: &str) -> String {
        let id = self.rows(&format!("SELECT id FROM swimlanes WHERE name = '{name}'"));
        id[0]["id"].as_str().unwrap().to_owned()
    }

    fn hold(&self, kind: HeldMoveKind) -> HeldMove {
        let held = HeldMove {
            column_id: self.column_id("Code Review"),
            session_id: "session".to_owned(),
            kind,
            row_id: (kind == HeldMoveKind::Row).then(|| "on".to_owned()),
            target_name: Some("Testing".to_owned()),
        };
        let mut held_moves = self.workflow().held_moves.borrow_mut();
        held_moves.insert("task".to_owned(), held.clone());
        self.workflow().has_recovery.set(true);
        held
    }

    fn held(&self) -> Option<HeldMove> {
        self.workflow().held_moves.borrow().get("task").cloned()
    }
}

fn keep_going() -> String {
    row("go", "send_message", None, None)
}

fn move_on() -> String {
    row("on", "move_to_column", None, None)
}

#[test]
fn a_step_is_judged_unless_a_row_sent_a_message() {
    let deliver = json!([{ "value": { "deliver": "Keep\ngoing" } }]);
    for (rows, replies, steps, groups) in [
        (vec![keep_going()], json!({ "run": deliver }), 0, 1),
        (
            vec![keep_going()],
            json!({ "run": deliver, "paste": [{ "fails": "It is gone" }] }),
            1,
            1,
        ),
        (vec![keep_going()], json!({}), 1, 1),
        (vec![], json!({}), 1, 0),
    ] {
        let flow = Flow::new(&rows, &replies);
        flow.end(&json!({}));
        assert_eq!(flow.rows_run().len(), groups, "{replies}");
        let asked = flow.steps();
        assert_eq!(asked.len(), steps, "{replies}");
        for step in asked {
            assert_eq!(step.column_id, flow.column_id("Code Review"));
            assert_eq!(step.turn, turn_with(&json!({})));
            assert!(!step.accept_held && step.released_move.is_none());
        }
    }
}

#[test]
fn a_task_in_no_running_workflow_has_no_step() {
    let replies = json!({ "run": [{ "value": { "deliver": "Keep\ngoing" } }] });
    let flow = Flow::new(&[keep_going()], &replies);
    flow.workflow().running.take();
    flow.end(&json!({}));
    assert_eq!(flow.asked("paste").len(), 1);
    assert!(flow.steps().is_empty());
}

#[test]
fn a_step_is_told_what_the_conditions_were_answered() {
    let why = "Two findings are still open.";
    let answers = json!({ "clean": { "met": false, "reason": why } });
    let answer = json!({ "after": 10, "value": { "ok": true, "answers": answers } });
    let clean = row("clean", "move_to_column", None, Some("The review is clean"));

    let flow = Flow::new(
        std::slice::from_ref(&clean),
        &json!({ "check": [answer.clone()] }),
    );
    flow.end(&json!({}));
    assert_eq!(flow.rows_run(), [json!(["clean"])]);
    let steps = flow.steps();
    assert_eq!(steps.len(), 1);
    assert_eq!(json!(steps[0].row_condition_answers), answers);

    // The agent works again, on the same turn.
    let flow = Flow::new(
        &[clean.clone(), keep_going()],
        &json!({ "check": [answer.clone()] }),
    );
    flow.app.runner.turn_ended(turn_with(&json!({})), false);
    flow.bench.settle();
    flow.bench.tick(1_500.0);
    flow.bench.settle();
    flow.app.activity("session", "thinking");
    flow.settle();
    assert!(flow.rows_run().is_empty());
    assert_eq!(flow.steps().len(), 1);
    let skip = json!({ "status": "skipped", "detail": "The agent was not idle when this was due to run." });
    let runs = flow.rows("SELECT status, detail FROM automation_runs");
    assert_eq!(runs, json!([skip, skip]));

    // Another turn began, and is over again.
    let flow = Flow::new(&[clean], &json!({ "check": [answer] }));
    flow.app.runner.turn_ended(turn_with(&json!({})), false);
    flow.bench.settle();
    flow.bench.tick(1_500.0);
    flow.bench.settle();
    flow.begin_turn(2.0);
    flow.app.event("turn_failed", None);
    flow.settle();
    assert!(flow.rows_run().is_empty());
    assert!(flow.steps().is_empty());
}

#[test]
fn a_held_turn_and_its_end_run_each_row_and_the_step_once() {
    let exit = row(
        "exit",
        "send_message",
        Some("Implementation: complete"),
        None,
    );
    let rows = [keep_going(), exit];
    let session = json!({ "activity": "thinking", "background": true });
    let flow = |outcome: StepOutcome| {
        let flow = Flow::with_session(&rows, &json!({}), &session);
        flow.will([outcome]);
        flow
    };

    let judged_flow = flow(judged(WorkflowStepVerdict::Working));
    judged_flow.end_held();
    assert_eq!(judged_flow.rows_run(), [json!(["exit"])]);
    let steps = judged_flow.steps();
    assert_eq!(steps.len(), 1);
    assert!(steps[0].accept_held);
    assert_eq!(judged_flow.told(), ["ended session"]);
    judged_flow.drain();
    assert_eq!(judged_flow.rows_run(), [json!(["go"])]);
    assert!(judged_flow.steps().is_empty());
    let told = judged_flow.told();
    assert!(told.contains(&"drained task".to_owned()), "{told:?}");
    assert!(!told.contains(&"ended session".to_owned()), "{told:?}");

    // The held pass found no verdict, so the end of the turn does it all.
    let unjudged = flow(StepOutcome::Dropped);
    unjudged.end_held();
    assert_eq!((unjudged.rows_run().len(), unjudged.steps().len()), (1, 1));
    unjudged.drain();
    assert_eq!(unjudged.rows_run(), [json!(["exit", "go"])]);
    assert_eq!(unjudged.steps().len(), 1);

    // There was no held pass.
    let alone = flow(StepOutcome::Dropped);
    alone.drain();
    assert_eq!(alone.rows_run(), [json!(["exit", "go"])]);
    assert_eq!(alone.steps().len(), 1);

    // No workflow runs.
    let ordinary = flow(StepOutcome::Dropped);
    ordinary.workflow().running.take();
    ordinary.end_held();
    assert!(ordinary.rows_run().is_empty());
    assert!(ordinary.steps().is_empty());

    // The reply ends as the one that was judged as at work.
    kangentic_port_fixtures::keep_every_line();
    let lines = super::held::Lines::default();
    let _listening = tracing::subscriber::set_default(lines.clone());
    let again = flow(StepOutcome::Dropped);
    again.workflow().repeats_working.set(true);
    again.end_held();
    assert!(again.steps().is_empty());
    assert!(lines.say("'s held turn repeats its working verdict in "));
    again.drain();
    assert_eq!(again.rows_run(), [json!(["exit"]), json!(["go"])]);
    assert!(again.steps().is_empty());
}

/// The held move names its column as the task's own board writes it.
#[test]
fn a_move_that_waits_names_the_column_of_the_tasks_own_board() {
    let second = "INSERT INTO boards (id, name, position, is_home, created_at) VALUES ('bugs', 'Bugfix', 1, 0, 't');
        UPDATE swimlanes SET board_id = 'bugs' WHERE name = 'Code Review';
        INSERT INTO swimlanes (id, board_id, name, position, color, created_at)
            VALUES ('bugs-testing', 'bugs', 'TESTING', 99, '#111111', 't')";
    let replies = json!({ "run": [{ "value": { "heldMove": "on" } }] });
    let flow = Flow::new(&[move_on(), second.to_owned()], &replies);
    *flow.workflow().held_by.borrow_mut() = Some("Held".to_owned());
    flow.end(&json!({}));
    let held = flow.workflow().row_moves.take();
    let names: Vec<_> = held
        .iter()
        .map(|held| held.target_name.as_deref())
        .collect();
    assert_eq!(names, [Some("TESTING")]);
}

#[test]
fn a_rows_move_waits_for_background_work() {
    let why = "Held: the move waits until the agent's background command boeb2h7eo ends.";
    let replies = json!({ "run": [
        { "value": { "heldMove": "on" } }, { "value": { "move": { "column": "Testing" } } },
    ] });
    let flow = Flow::new(&[move_on()], &replies);
    *flow.workflow().held_by.borrow_mut() = Some(why.to_owned());
    flow.end(&json!({}));
    let runs = flow.asked("run");
    assert_eq!(
        (&runs[0][4]["hold"], &runs[0][4]["release"]),
        (&json!(why), &json!([]))
    );
    assert!(flow.steps().is_empty());
    let held = RowMove {
        row_id: "on".to_owned(),
        target_name: Some("Testing".to_owned()),
        work_serial: 1.0,
    };
    assert_eq!(flow.workflow().row_moves.take(), [held]);

    // It is still open at the next end of a turn.
    let held = flow.hold(HeldMoveKind::Row);
    flow.end(&json!({}));
    assert!(flow.rows_run().is_empty() && flow.steps().is_empty());
    assert_eq!(flow.held(), Some(held));

    flow.workflow().held_by.take();
    flow.end(&json!({}));
    let runs = flow.asked("run");
    assert_eq!(runs.len(), 1);
    assert_eq!(
        (&runs[0][4]["hold"], &runs[0][4]["release"]),
        (&Value::Null, &json!(["on"]))
    );
    assert_eq!(flow.column(), "Testing");
    assert!(flow.steps().is_empty());
    assert_eq!(flow.held(), None);
}

#[test]
fn a_rows_held_move_that_does_not_happen_is_held_again() {
    let flow = Flow::new(&[move_on()], &json!({}));
    let held = flow.hold(HeldMoveKind::Row);
    flow.end(&json!({}));
    assert_eq!(flow.rows_run(), [json!(["on"])]);
    assert_eq!(flow.held(), Some(held));

    let flow = Flow::new(
        &[move_on()],
        &json!({ "run": [{ "fails": "It fell over" }] }),
    );
    let held = flow.hold(HeldMoveKind::Row);
    flow.end(&json!({}));
    let reports = flow.asked("report");
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0][4], json!({ "stage": "pass" }));
    assert_eq!(flow.held(), Some(held));

    // The row is gone, so the turn is judged as any other.
    let flow = Flow::new(&[], &json!({}));
    flow.hold(HeldMoveKind::Row);
    flow.end(&json!({}));
    let steps = flow.steps();
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].released_move, None);
    assert_eq!(flow.held(), None);
}

#[test]
fn a_steps_held_move_is_made_when_the_background_work_has_ended() {
    kangentic_port_fixtures::keep_every_line();
    let lines = super::held::Lines::default();
    let _listening = tracing::subscriber::set_default(lines.clone());
    for (kind, released) in [
        (HeldMoveKind::Step, ReleasedMove::Step),
        (HeldMoveKind::NoChanges, ReleasedMove::NoChanges),
    ] {
        for (outcome, is_held_again, results) in [
            (judged(WorkflowStepVerdict::Done), false, 1),
            (judged(WorkflowStepVerdict::MoveFailed), true, 1),
            (StepOutcome::Dropped, true, 0),
            (StepOutcome::NewerTurn, false, 0),
        ] {
            let flow = Flow::new(
                &[keep_going()],
                &json!({ "reply": says(&["Stopped the gate shell."]) }),
            );
            let held = flow.hold(kind);
            flow.will([outcome]);
            flow.end(&json!({}));
            assert!(flow.rows_run().is_empty());
            let steps = flow.steps();
            assert_eq!(steps.len(), 1);
            assert_eq!(steps[0].released_move, Some(released));
            assert_eq!(
                steps[0].agent_reply.as_deref(),
                Some("Stopped the gate shell.")
            );
            assert_eq!(flow.held(), is_held_again.then_some(held));
            assert_eq!(flow.workflow().results.borrow().len(), results);
        }
    }
    assert!(lines.say("'s held move in "));
}

#[test]
fn a_held_move_that_fails_is_held_again_while_its_recovery_lasts() {
    for has_recovery in [true, false] {
        let flow = Flow::new(&[], &json!({}));
        let held = flow.hold(HeldMoveKind::Step);
        flow.workflow().has_recovery.set(has_recovery);
        let broken = Err("It fell over".to_owned());
        flow.workflow().outcomes.borrow_mut().push_back(broken);
        flow.end(&json!({}));
        assert_eq!(flow.asked("report").len(), 1);
        assert_eq!(flow.held(), has_recovery.then_some(held));
    }
}

#[test]
fn a_held_move_ends_with_a_question_to_the_owner() {
    let reply = "Two layouts would work here.\n\nNeeds owner: which layout do you want?";
    let flow = Flow::new(&[], &json!({ "reply": says(&[reply, reply]) }));
    flow.hold(HeldMoveKind::Step);
    flow.end(&json!({}));
    let steps = flow.steps();
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].released_move, None);
    assert_eq!(flow.held(), None);
}

#[test]
fn a_held_move_of_another_place_is_not_made() {
    // Another column keeps it. Another session drops it.
    for (is_other_session, is_kept) in [(false, true), (true, false)] {
        let flow = Flow::new(&[], &json!({}));
        let mut held = flow.hold(HeldMoveKind::Step);
        if is_other_session {
            held.session_id = "session-crashed".to_owned();
        } else {
            held.column_id = "another-column".to_owned();
        }
        let mut held_moves = flow.workflow().held_moves.borrow_mut();
        held_moves.insert("task".to_owned(), held.clone());
        drop(held_moves);
        flow.end(&json!({}));
        let steps = flow.steps();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].released_move, None);
        assert_eq!(flow.held(), is_kept.then_some(held));
    }
}

#[test]
fn a_reply_that_says_nothing_changes_runs_no_row_before_its_step() {
    let reply =
        "I read the handler and its tests.\n\nNo changes needed: the route already returns 404.";
    let replies = json!({ "reply": says(&[reply]) });
    let flow = Flow::new(&[keep_going()], &replies);
    flow.end(&json!({}));
    assert!(flow.rows_run().is_empty());
    assert_eq!(flow.steps().len(), 1);

    for is_paused in [false, true] {
        let flow = Flow::new(&[keep_going()], &replies);
        flow.workflow().running.take();
        flow.workflow().is_paused.set(is_paused);
        flow.end(&json!({}));
        assert_eq!(flow.rows_run(), [json!(["go"])]);
        assert!(flow.steps().is_empty());
    }
}

#[test]
fn a_workflows_task_is_no_stopped_one_for_its_column() {
    let replies = json!({ "reply": says(&["Needs owner: which one?"]) });
    let flow = Flow::new(&[keep_going()], &replies);
    flow.end(&json!({}));
    let events = flow.bench.events();
    let asked = |part: &str| events.iter().filter(|event| event[0] == part).count();
    assert_eq!((asked("run"), asked("check")), (1, 0));
    assert_eq!(flow.rows("SELECT id FROM automation_runs"), json!([]));
}

#[test]
fn a_verdict_is_handed_on_with_the_start_of_its_turn() {
    let flow = Flow::new(&[], &json!({}));
    flow.will([judged(WorkflowStepVerdict::Stopped)]);
    flow.end(&json!({ "turnStartedAt": VISIT + 1.0 }));
    let results = flow.workflow().results.take();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].0.verdict, WorkflowStepVerdict::Stopped);
    assert_eq!((results[0].1, results[0].2), (Some(VISIT + 1.0), None));
}

#[test]
fn a_step_that_finds_newer_work_is_judged_again_after_it() {
    let flow = Flow::new(&[], &json!({ "reply": says(&["Verdict: Ready"]) }));
    let (terminal, changes) = (
        flow.app.terminal().clone(),
        json!({ "serial": 2, "activity": "thinking",
        "anchor": { "agentSessionId": "conversation", "byteOffset": 1_200 } }),
    );
    *flow.workflow().during_step.borrow_mut() = Some(Box::new(move || {
        terminal.change("session", changes.as_object().unwrap().clone());
    }));
    flow.will([StepOutcome::NewerTurn]);
    flow.end(&json!({}));
    assert_eq!(flow.steps().len(), 1);
    assert!(flow.app.inner.inner.abandoned.has("session"));

    flow.app.activity("session", "idle");
    flow.settle();
    let steps = flow.steps();
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].turn, turn_with(&json!({ "workSerial": 2 })));
    assert!(!flow.app.inner.inner.abandoned.has("session"));
}

#[test]
fn a_recap_has_no_step() {
    let flow = Flow::new(&[], &json!({}));
    let now = flow.bench.timers.now_ms();
    let kind = super::messages::recap_kind("expired");
    flow.app.inner.inner.recaps.mark("session", kind);
    flow.app.activity("session", "idle");
    flow.end(&json!({ "turnStartedAt": now - 10.0 }));
    assert!(flow.steps().is_empty());
    flow.end(&json!({ "turnStartedAt": now + 80_000.0 }));
    assert_eq!(flow.steps().len(), 1);
}

const SAID: &str = "Created docs/livec.md with \"Hello from C\" content.";

fn step_run(at: &str) -> String {
    format!(
        "INSERT INTO automation_runs (id, automation_id, automation_name, type, task_id, swimlane_id, trigger, status, condition_met, started_at)
         VALUES ('step', 'workflow-step', 'Step', 'workflow_step', 'task', (SELECT swimlane_id FROM tasks), 'turn_end', 'skipped', 0, '{at}')"
    )
}

#[test]
fn a_session_that_is_back_has_its_last_turn_judged() {
    let replies = json!({ "reply": says(&[SAID]) });
    // The second was judged before the reply.
    for rows in [
        vec![keep_going()],
        vec![keep_going(), step_run("2026-12-23T09:00:59.999Z")],
    ] {
        let flow = Flow::new(&rows, &replies);
        flow.will([judged(WorkflowStepVerdict::Done)]);
        flow.resume();
        let events = flow.bench.events();
        let reads: Vec<&Value> = events.iter().filter(|event| event[0] == "reply").collect();
        assert_eq!(reads.len(), 1);
        assert_eq!(reads[0][2], Value::Null);
        assert!(events.iter().all(|event| event[0] != "run"));
        let steps = flow.steps();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].column_id, flow.column_id("Code Review"));
        assert_eq!(steps[0].turn.turn_started_at, None);
        assert_eq!(steps[0].agent_reply.as_deref(), Some(SAID));
        assert_eq!(flow.workflow().results.borrow().len(), 1);
    }
}

#[test]
fn a_session_that_is_back_with_nothing_new_has_no_step() {
    let old = json!([{ "value": { "text": SAID, "uuid": "u", "ts": VISIT - 1.0 } }]);
    for (rows, reply) in [
        (vec![step_run("2026-12-23T09:01:00.000Z")], says(&[SAID])),
        (vec![], old),
        (vec![], json!([])),
    ] {
        let flow = Flow::new(&rows, &json!({ "reply": reply }));
        flow.resume();
        assert_eq!(flow.asked("reply").len(), 1);
        assert!(flow.steps().is_empty());
        let resumes = flow
            .told()
            .iter()
            .filter(|told| *told == "resumed task")
            .count();
        assert_eq!(resumes, rows.len());
    }
}

#[test]
fn a_session_that_is_not_the_tasks_own_is_not_read() {
    let replies = json!({ "reply": says(&[SAID]) });
    let replaced = "UPDATE tasks SET session_id = 'other'".to_owned();
    let archived = "UPDATE tasks SET archived_at = 't'".to_owned();
    for rows in [vec![replaced], vec![archived]] {
        let flow = Flow::new(&rows, &replies);
        flow.resume();
        assert!(flow.asked("reply").is_empty());
        assert!(flow.steps().is_empty());
    }
    let newer = Flow::new(&[], &replies);
    newer.begin_turn(2.0);
    newer.resume();
    assert!(newer.asked("reply").is_empty() && newer.steps().is_empty());

    let ordinary = Flow::new(&[], &replies);
    ordinary.workflow().running.take();
    ordinary.resume();
    assert!(ordinary.asked("reply").is_empty() && ordinary.steps().is_empty());
}

#[test]
fn a_session_that_is_back_is_waited_for() {
    let replies = json!({ "reply": says(&[SAID]) });
    // Its agent never gets to its prompt.
    let flow = Flow::with_session(&[], &replies, &json!({ "activity": "thinking" }));
    flow.resume();
    flow.bench.tick(120_000.0);
    flow.settle();
    assert!(flow.asked("reply").is_empty() && flow.steps().is_empty());

    // It is at its prompt, and its terminal is never quiet.
    let flow = Flow::new(&[], &replies);
    flow.app
        .runner
        .session_resumed(resumed(SessionResumer::User));
    flow.bench.settle();
    for _ in 0..120 {
        flow.bench.tick(1_000.0);
        flow.app.terminal().output("session");
        flow.bench.settle();
    }
    assert_eq!(flow.steps().len(), 1);

    // The task moves on meanwhile.
    let flow = Flow::new(&[], &replies);
    flow.app
        .runner
        .session_resumed(resumed(SessionResumer::User));
    flow.bench.settle();
    flow.app.inner.inner.passes.supersede("task", false);
    flow.settle();
    assert!(flow.asked("reply").is_empty() && flow.steps().is_empty());
}

#[test]
fn the_end_of_a_turn_goes_before_a_session_that_is_back() {
    for (events, groups) in [
        (["back", "ended"], 2),
        (["ended", "back"], 2),
        (["back", "back"], 1),
    ] {
        let said = json!({ "text": SAID, "uuid": "u", "ts": VISIT + 60_000.0 });
        let replies = json!({ "run": [{ "after": 10 }], "reply": [{}, { "value": said }] });
        let flow = Flow::new(&[keep_going()], &replies);
        // A pass is under way when they happen.
        for event in ["ended"].into_iter().chain(events) {
            if event == "ended" {
                flow.app.runner.turn_ended(turn_with(&json!({})), false);
            } else {
                flow.app
                    .runner
                    .session_resumed(resumed(SessionResumer::User));
            }
            flow.bench.settle();
        }
        flow.settle();
        assert_eq!(flow.rows_run().len(), groups);
        assert_eq!(flow.steps().len(), 2);
    }
}

#[test]
fn an_attempt_of_recovery_takes_its_turn() {
    let flow = Flow::new(&[], &json!({}));
    let attempt = || {
        flow.app
            .runner
            .attempt_recovery("project", "task", "session")
    };
    let (over, wait) = oneshot::channel();
    *flow.workflow().attempt.borrow_mut() = Some(wait);
    attempt();
    flow.bench.settle();
    assert_eq!(flow.told(), ["attempt task"]);

    // One attempt waits for the other, and the end of a turn takes its place.
    attempt();
    assert!(flow.told().is_empty());
    flow.app.runner.turn_ended(turn_with(&json!({})), false);
    flow.bench.settle();
    assert_eq!(flow.told(), ["ended session", "dropped task"]);
    // Nor does an attempt take the place of the end of a turn.
    attempt();
    assert_eq!(flow.told(), ["dropped task"]);
    over.send(()).unwrap();
    flow.settle();
    assert!(flow.told().is_empty());
    assert_eq!(flow.steps().len(), 1);
}

/// A nudge that is typed before the verdict is in would tell an agent to go on whose task is done.
#[test]
fn an_attempt_of_recovery_waits_for_the_check_of_the_last_turn() {
    let said = json!({ "text": SAID, "uuid": "u", "ts": VISIT + 60_000.0 });
    let replies = json!({ "reply": [{ "after": 10, "value": said }] });
    let flow = Flow::new(&[], &replies);
    flow.will([judged(WorkflowStepVerdict::Done)]);
    flow.app.runner.turn_ended(turn_with(&json!({})), false);
    flow.bench.settle();
    flow.bench.tick(1_500.0);
    flow.bench.settle();
    assert_eq!(flow.asked("reply").len(), 1);
    flow.told();

    flow.app
        .runner
        .attempt_recovery("project", "task", "session");
    flow.bench.settle();
    assert!(flow.told().is_empty());
    assert!(flow.workflow().results.borrow().is_empty());

    flow.bench.tick(10.0);
    flow.bench.settle();
    assert_eq!(flow.workflow().results.borrow().len(), 1);
    assert_eq!(flow.told(), ["attempt task"]);
}

#[test]
fn what_breaks_is_reported_with_its_stage() {
    let broken = || Err("It fell over".to_owned());
    let stage = |flow: &Flow| {
        let reports = flow.asked("report");
        assert_eq!(reports.len(), 1);
        reports[0][4]["stage"].clone()
    };
    kangentic_port_fixtures::keep_every_line();
    let lines = super::held::Lines::default();
    let _listening = tracing::subscriber::set_default(lines.clone());
    let flow = Flow::new(&[], &json!({ "reply": says(&[SAID, SAID]) }));
    flow.workflow()
        .outcomes
        .borrow_mut()
        .extend([broken(), broken()]);
    flow.end(&json!({}));
    assert_eq!(stage(&flow), "pass");
    assert!(lines.say("[turn-end] Pass failed for task task: It fell over"));
    flow.resume();
    assert_eq!(stage(&flow), "catch_up");
    flow.workflow().attempt_fails.set(true);
    flow.app
        .runner
        .attempt_recovery("project", "task", "session");
    flow.settle();
    assert_eq!(stage(&flow), "recovery");
}

#[test]
fn a_workflow_hears_what_its_session_does() {
    let flow = Flow::new(&[], &json!({}));
    flow.app.activity("session", "thinking");
    flow.app.activity("session", "idle");
    flow.bench.settle();
    let heard = [
        "activity session thinking",
        "activity session idle",
        "idle session",
    ];
    assert_eq!(flow.told(), heard);
    for (kind, detail, is_failed) in [
        ("prompt", None, false),
        ("interrupted", Some("internal"), false),
        ("interrupted", None, true),
        ("turn_failed", None, true),
    ] {
        flow.app.event(kind, detail);
        let heard: &[&str] = if is_failed { &["failed session"] } else { &[] };
        assert_eq!(flow.told(), heard, "{kind}");
    }
}

#[test]
fn a_workflow_is_told_of_the_task_itself_and_who_let_it_go_on() {
    let flow = Flow::new(&[], &json!({ "reply": says(&[SAID]) }));
    flow.will([judged(WorkflowStepVerdict::Stopped)]);
    flow.end(&json!({}));
    assert_eq!(flow.aimed(), [("after_step", None)]);
    let asked = flow.workflow().asked.take();
    assert!(
        asked.contains(&json!(["step_applies", "project"])),
        "{asked:?}"
    );

    for resumed_by in [SessionResumer::User, SessionResumer::Recovery] {
        let flow = Flow::new(&[], &json!({ "reply": says(&[SAID]) }));
        flow.will([judged(WorkflowStepVerdict::Stopped)]);
        flow.resume_by(resumed_by);
        assert_eq!(flow.aimed(), [("after_step", Some(resumed_by))]);
        assert_eq!(flow.workflow().results.take()[0].2, Some(resumed_by));

        let rows = [step_run("2026-12-23T09:01:00.000Z")];
        let flow = Flow::new(&rows, &json!({ "reply": says(&[SAID]) }));
        flow.resume_by(resumed_by);
        assert_eq!(flow.aimed(), [("resume_recovery", Some(resumed_by))]);

        // At its usage limit a reply that nobody judged is left to recovery too, and another session's wait is none.
        for (waiting, next) in [("session", "resume_recovery"), ("other", "after_step")] {
            let flow = Flow::new(&[], &json!({ "reply": says(&[SAID]) }));
            flow.will([judged(WorkflowStepVerdict::Stopped)]);
            flow.workflow().at_limit.replace(Some(waiting.to_owned()));
            flow.resume_by(resumed_by);
            assert_eq!(flow.aimed(), [(next, Some(resumed_by))], "{waiting}");
            assert_eq!(flow.steps().len(), usize::from(waiting == "other"));
        }
    }

    let held = json!({ "activity": "thinking", "background": true });
    let flow = Flow::with_session(
        &[],
        &json!({ "reply": says(&["On it.\n\nImplementation: working"]) }),
        &held,
    );
    flow.will([judged(WorkflowStepVerdict::Working)]);
    flow.end_held();
    let repeats = json!([
        "repeats_working_verdict",
        "task",
        flow.column_id("Code Review"),
        "Implementation: working"
    ]);
    let asked = flow.workflow().asked.take();
    assert!(asked.contains(&repeats), "{asked:?}");
    flow.drain();
    let calls: Vec<_> = flow.aimed().into_iter().map(|(call, _)| call).collect();
    assert_eq!(calls, ["after_step", "note_held_turn_drained"]);

    let flow = Flow::new(
        &[move_on()],
        &json!({ "run": [{ "value": { "heldMove": "on" } }] }),
    );
    flow.end(&json!({}));
    assert_eq!(flow.aimed(), [("hold_row_move", None)]);
    let asked = flow.workflow().asked.take();
    assert!(
        asked.contains(&json!(["held_move_reason", "session"])),
        "{asked:?}"
    );
}

#[test]
fn a_turn_whose_end_was_told_as_held_is_still_so_when_it_is_taken_up_again() {
    let flow = Flow::new(&[], &json!({}));
    let (terminal, changes) = (
        flow.app.terminal().clone(),
        json!({ "serial": 2, "activity": "thinking", "background": true,
        "anchor": { "agentSessionId": "conversation", "byteOffset": 1_200 } }),
    );
    *flow.workflow().during_step.borrow_mut() = Some(Box::new(move || {
        terminal.change("session", changes.as_object().unwrap().clone());
    }));
    flow.will([StepOutcome::NewerTurn, judged(WorkflowStepVerdict::Working)]);
    flow.end(&json!({ "heldReported": true }));
    assert!(flow.app.inner.inner.abandoned.has("session"));

    // The newer turn is judged while its background work holds it. Then it ends, and says nothing.
    flow.app
        .runner
        .turn_held(turn_with(&json!({ "workSerial": 2 })));
    flow.settle();
    assert_eq!(flow.steps().len(), 2);
    flow.told();
    flow.app.activity("session", "idle");
    flow.settle();
    assert!(flow.steps().is_empty());
    let told = flow.told();
    assert!(told.contains(&"drained task".to_owned()), "{told:?}");
}

#[test]
fn a_held_move_is_made_in_a_held_turn_too() {
    let session = json!({ "activity": "thinking", "background": true });
    let flow = Flow::with_session(&[], &json!({}), &session);
    flow.hold(HeldMoveKind::Step);
    flow.will([judged(WorkflowStepVerdict::Done)]);
    flow.end_held();
    let steps = flow.steps();
    assert_eq!(steps.len(), 1);
    assert_eq!(
        (steps[0].released_move, steps[0].accept_held),
        (Some(ReleasedMove::Step), true)
    );
    assert_eq!(flow.held(), None);

    let replies = json!({ "run": [{ "value": { "deliver": "Keep\ngoing" } }] });
    let flow = Flow::with_session(&[move_on()], &replies, &session);
    flow.hold(HeldMoveKind::Row);
    flow.end_held();
    let events = flow.bench.events();
    let asked = |part: &str| events.iter().filter(|event| event[0] == part).count();
    assert_eq!((asked("run"), asked("paste")), (1, 1));
    assert!(flow.steps().is_empty());
}

#[test]
fn a_held_move_waits_on_when_its_pass_comes_to_nothing() {
    let is_untouched = |flow: &Flow, held: HeldMove, is_abandoned: bool| {
        assert!(flow.rows_run().is_empty() && flow.steps().is_empty());
        assert_eq!(flow.held(), Some(held));
        assert_eq!(flow.app.inner.inner.abandoned.has("session"), is_abandoned);
    };
    // Newer work begins during the wait.
    let flow = Flow::new(&[], &json!({}));
    let held = flow.hold(HeldMoveKind::Step);
    flow.app.runner.turn_ended(turn_with(&json!({})), false);
    flow.bench.settle();
    flow.works_on(2.0);
    flow.settle();
    is_untouched(&flow, held, true);

    // The task moves on while the reply is read.
    let flow = Flow::new(&[], &json!({ "reply": [{ "after": 10 }] }));
    let held = flow.hold(HeldMoveKind::Step);
    flow.app.runner.turn_ended(turn_with(&json!({})), false);
    flow.bench.settle();
    flow.bench.tick(1_500.0);
    flow.bench.settle();
    assert_eq!(flow.asked("reply").len(), 1);
    flow.app.inner.inner.passes.supersede("task", false);
    flow.settle();
    is_untouched(&flow, held, false);

    // The agent works past the wait.
    let flow = Flow::with_session(&[], &json!({}), &json!({ "activity": "thinking" }));
    let held = flow.hold(HeldMoveKind::Step);
    flow.end(&json!({}));
    flow.bench.tick(120_000.0);
    flow.settle();
    is_untouched(&flow, held, false);
}

#[test]
fn a_held_move_does_not_take_the_place_of_a_newer_one() {
    let flow = Flow::new(&[], &json!({}));
    let mut newer = flow.hold(HeldMoveKind::Step);
    newer.target_name = Some("Merge".to_owned());
    let (workflow, held) = (flow.workflow().clone(), newer.clone());
    *flow.workflow().during_step.borrow_mut() = Some(Box::new(move || {
        workflow
            .held_moves
            .borrow_mut()
            .insert("task".to_owned(), held);
    }));
    flow.end(&json!({}));
    assert_eq!(flow.steps().len(), 1);
    assert_eq!(flow.held(), Some(newer));
}

#[test]
fn a_message_is_verified_as_its_tasks_agent_is() {
    let named = "UPDATE tasks SET agent = 'codex'".to_owned();
    let replies = json!({ "run": [{ "value": { "deliver": "Go on" } }] });
    for has_one in [true, false] {
        let by_row = Flow::new(&[keep_going(), named.clone()], &replies);
        by_row.app.inner.verifiers.has_one.set(has_one);
        by_row.end(&json!({}));

        let after_move = Flow::new(std::slice::from_ref(&named), &json!({}));
        after_move.app.inner.verifiers.has_one.set(has_one);
        let moves = &after_move.app.inner.moves;
        moves.deliver_after_move("project", "task", "Testing", "Go on", None);
        after_move.settle();

        for flow in [by_row, after_move] {
            let asked = flow.app.inner.verifiers.asked.take();
            assert_eq!(asked, [json!(["project", "codex", "task"])]);
            assert_eq!(flow.app.terminal().verified.take(), [has_one]);
        }
    }
}

#[test]
fn a_task_that_moved_on_has_no_step() {
    // While its rows run.
    let flow = Flow::new(&[keep_going()], &json!({ "run": [{ "after": 10 }] }));
    flow.app.runner.turn_ended(turn_with(&json!({})), false);
    flow.bench.settle();
    flow.bench.tick(1_500.0);
    flow.bench.settle();
    assert_eq!(flow.rows_run().len(), 1);
    flow.app.inner.inner.passes.supersede("task", false);
    flow.settle();
    assert!(flow.steps().is_empty());

    // While the reply of a session that is back is read.
    let said = json!({ "text": SAID, "uuid": "u", "ts": VISIT + 60_000.0 });
    let flow = Flow::new(&[], &json!({ "reply": [{ "after": 10, "value": said }] }));
    flow.app
        .runner
        .session_resumed(resumed(SessionResumer::User));
    flow.bench.settle();
    flow.bench.tick(1_500.0);
    flow.bench.settle();
    assert_eq!(flow.asked("reply").len(), 1);
    flow.app.inner.inner.passes.supersede("task", false);
    flow.settle();
    assert!(flow.steps().is_empty());
}

#[test]
fn a_row_sends_its_message_while_background_work_goes_on() {
    let exit = row(
        "exit",
        "send_message",
        Some("Implementation: complete"),
        None,
    );
    let session = json!({ "activity": "thinking", "background": true });
    let replies = json!({ "run": [{ "value": { "deliver": "Keep\ngoing" } }] });
    let flow = Flow::with_session(&[exit], &replies, &session);
    flow.end_held();
    assert_eq!(flow.asked("paste").len(), 1);
    assert!(flow.steps().is_empty());
}

#[test]
fn a_rows_held_move_to_a_column_that_is_not_there_names_none() {
    let nowhere =
        "UPDATE column_automations SET config_json = '{\"targetColumn\":\"Nowhere\"}'".to_owned();
    let replies = json!({ "run": [{ "value": { "heldMove": "on" } }] });
    let flow = Flow::new(&[move_on(), nowhere], &replies);
    flow.end(&json!({}));
    let held = RowMove {
        row_id: "on".to_owned(),
        target_name: None,
        work_serial: 1.0,
    };
    assert_eq!(flow.workflow().row_moves.take(), [held]);
}

/// The turn of a project that does not open is nobody's: nothing runs, and nothing is reported as broken.
#[test]
fn a_turn_of_a_project_that_does_not_open_runs_nothing() {
    let flow = Flow::new(&[keep_going()], &json!({}));
    flow.end(&json!({ "projectId": "nowhere" }));
    let events = flow.bench.events();
    let is_of = |part: &str| events.iter().any(|event| event[0] == part);
    assert!(!is_of("report") && !is_of("run"), "{events:?}");
    assert!(flow.steps().is_empty());
}

#[test]
fn a_held_move_of_a_row_that_is_no_longer_for_the_task_runs_nothing_and_waits_on() {
    let narrowed =
        "UPDATE column_automations SET filter_json = '{\"labels\":[\"urgent\"]}'".to_owned();
    let flow = Flow::new(&[move_on(), narrowed], &json!({}));
    let held = flow.hold(HeldMoveKind::Row);
    flow.end(&json!({}));
    assert!(flow.rows_run().is_empty());
    assert_eq!(flow.held(), Some(held));
}

/// A check that answers after 10 ms, so that the board can change while it is asked.
fn slow_check(answer: &Value) -> Value {
    json!([{ "after": 10, "value": answer }])
}

/// Ends a turn, and stops while the check of the row's condition is open.
fn ask_the_condition(flow: &Flow) {
    flow.app.runner.turn_ended(turn_with(&json!({})), false);
    flow.bench.settle();
    flow.bench.tick(1_500.0);
    flow.bench.settle();
    assert_eq!(flow.asked("check").len(), 1);
}

fn conditional_move() -> String {
    row("on", "move_to_column", None, Some("The review is clean"))
}

fn met() -> Value {
    slow_check(&json!({ "ok": true, "answers": { "on": { "met": true, "reason": "Clean." } } }))
}

#[test]
fn a_row_does_not_run_when_the_log_of_its_skips_cannot_be_read() {
    let gap = json!({ "ok": false, "cause": "unavailable", "reason": "No agent." });
    let flow = Flow::new(&[conditional_move()], &json!({ "check": slow_check(&gap) }));
    ask_the_condition(&flow);
    flow.app
        .inner
        .inner
        .database
        .execute_batch("ALTER TABLE automation_runs RENAME TO elsewhere")
        .unwrap();
    flow.settle();
    let events = flow.bench.events();
    assert!(!events.iter().any(|event| event[0] == "run"), "{events:?}");
    let is_of_the_pass = |event: &Value| event[0] == "report" && event[4]["stage"] == json!("pass");
    assert!(events.iter().any(is_of_the_pass), "{events:?}");
}

#[test]
fn a_task_taken_out_of_its_workflow_while_its_rows_are_asked_gets_no_held_move() {
    let replies = json!({ "check": met(), "run": [{ "value": { "heldMove": "on" } }] });
    let flow = Flow::new(&[conditional_move()], &replies);
    ask_the_condition(&flow);
    flow.app
        .inner
        .inner
        .database
        .execute_batch("UPDATE tasks SET workflow_id = NULL")
        .unwrap();
    flow.settle();
    let events = flow.bench.events();
    assert!(events.iter().any(|event| event[0] == "run"), "{events:?}");
    assert!(
        !events.iter().any(|event| event[0] == "report"),
        "{events:?}"
    );
    assert!(flow.workflow().row_moves.borrow().is_empty());
}

#[test]
fn a_held_move_whose_rows_are_overtaken_by_newer_work_leaves_the_turn_for_later() {
    let flow = Flow::new(&[conditional_move()], &json!({ "check": met() }));
    // The row that waited is the one above.
    flow.hold(HeldMoveKind::Row);
    ask_the_condition(&flow);
    flow.works_on(2.0);
    flow.settle();
    assert!(flow.rows_run().is_empty());
    assert!(flow.app.inner.inner.abandoned.has("session"));
    assert_eq!(flow.held(), None);
}

#[test]
fn a_notice_of_a_row_reaches_the_desktop_and_then_the_phones() {
    let input =
        json!({ "title": "Review", "body": "Ready", "projectId": "project", "taskId": "task" });
    let replies = json!({ "run": [{ "value": { "notify": input } }] });
    let flow = Flow::new(&[keep_going()], &replies);
    flow.end(&json!({}));
    let notices = flow.asked("notice");
    assert_eq!(
        notices,
        [
            json!(["notice", "desktop", input]),
            json!(["notice", "phones", input])
        ]
    );
}

/// A row that moves the card ran as often as it may. What the owner typed would have moved it, so the task counts
/// as stopped.
#[test]
fn a_spent_row_that_waits_for_the_owners_words_stops_the_task_when_they_are_said() {
    let spent = "UPDATE column_automations SET max_runs = 1, text_match_source = 'user'".to_owned();
    let ran = "INSERT INTO automation_runs (id, automation_id, automation_name, type, task_id, swimlane_id, trigger, status, condition_met, started_at)
         VALUES ('before', 'on', 'Row on', 'move_to_column', 'task', (SELECT swimlane_id FROM tasks), 'turn_end', 'succeeded', 1, '2026-12-23T09:01:00.000Z')"
        .to_owned();
    let rows = [
        row("on", "move_to_column", Some("Ship it"), None),
        spent,
        ran,
    ];
    for (typed, is_stopped) in [("Ship it", true), ("Not yet", false)] {
        let replies = json!({ "user": [{ "value": { "messages": [typed] } }] });
        let flow = Flow::new(&rows, &replies);
        flow.workflow().running.take();
        // Without a place in the transcript there is nothing to read the words from.
        let anchor = json!({ "agentSessionId": "conversation", "byteOffset": 1_200 });
        flow.end(&json!({ "transcriptAnchor": anchor }));
        let stopped = flow.rows(
            "SELECT detail FROM automation_runs WHERE detail LIKE '%would have moved the card.%'",
        );
        let expected = if is_stopped {
            json!([{ "detail": "Stopped: \"Row on\" would have moved the card. Already ran once on this task, its limit." }])
        } else {
            json!([])
        };
        assert_eq!(stopped, expected, "{typed}");
    }
}
