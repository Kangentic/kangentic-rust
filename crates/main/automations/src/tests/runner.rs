//! What a column does when its agent ends a turn, for tasks in no running workflow. `workflow_turns.rs` has the
//! others.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_db_repositories::SwimlaneRepository;
use kangentic_shared_content::automations::manifest::is_exit_agent_row;
use kangentic_shared_domain::workflows::next_on_route;
use kangentic_shared_types::{
    ActivityState, AutoCommandMode, AutomationRunFailure, AutomationRunFailureStatus,
    AutomationRunStatus, AutomationTrigger, AutomationType, NotificationInput, OrUnknown,
    SessionEvent, SessionResumer, StopScriptFailedEvent, StringEnum, Task,
};
use kangentic_workflows::ResumedSession;
use kangentic_workflows::turn::turn_app::EndedTaskTurn;
use serde_json::{Value, json};

use super::bench::{Answer, Bench, Values, replay};
use super::messages::{TestDatabases, World, recap_kind};
use super::runs::{Parts, query};
use super::terminal::{Terminal, anchor_of};
use super::turn_ends::{self, outcome_of, read_json};
use super::{NoFailures, TestStamps};
use crate::adapters::adapter::OnProgress;
use crate::app::{AutomationNotices, Failure, StoppedTasks, TaskStop};
use crate::conditions::condition_check::ConditionCheckOutcome;
use crate::turn_end::move_target::route_of;
use crate::turn_end::{
    ColumnEngine, EngineCheck, EngineRun, TurnAnchored, TurnEndHost, TurnEndParts, TurnEndRunner,
};
use crate::*;

impl StoppedTasks for Bench {
    fn set_stopped(&self, task_id: &str, stop: Option<TaskStop>) {
        self.log(json!(["stopped", task_id, stop]));
    }
}

impl FailureWindow for Bench {
    fn is_destroyed(&self) -> bool {
        false
    }

    fn automation_run_failed(&self, failure: &AutomationRunFailure) {
        self.log(json!(["send", "automation:runFailed", failure]));
    }

    fn stop_script_failed(&self, _: &StopScriptFailedEvent) {}
}

/// Writes down each notice. No recording has one, so one that comes unasked fails its comparison.
struct NoticeLog(Rc<Bench>);

impl AutomationNotices for NoticeLog {
    fn show_desktop(&self, input: &NotificationInput) -> Result<(), Failure> {
        self.0.log(json!(["notice", "desktop", input]));
        Ok(())
    }

    fn notify_phones(&self, input: &NotificationInput) -> Result<(), Failure> {
        self.0.log(json!(["notice", "phones", input]));
        Ok(())
    }
}

/// `TransitionEngine`, which another task ports.
struct TestEngine(Parts, Rc<Bench>);

/// `TransitionEngine.prototype.executeTransition` of `fixtures/record/runner.ts`.
async fn run_group(ran: Value, run: EngineRun, bench: Rc<Bench>) -> AutomationRunSummary {
    if let Some(phase) = ran["progress"].as_str() {
        (run.on_progress)(phase);
    }
    let says = |result: Result<(), Failure>| {
        if let Err(error) = result {
            bench.log(json!(["refused", error.to_string()]));
        }
    };
    if let Some(message) = ran["deliver"].as_str() {
        let delivery = MessageDelivery {
            message: message.to_owned(),
            mode: OrUnknown::Known(AutoCommandMode::Immediate),
            signal: run.signal.clone(),
            run_id: "run".to_owned(),
        };
        says((run.deliver_to_agent)(delivery).await.map(drop));
    }
    if ran["notify"].is_object() {
        let input = serde_json::from_value(ran["notify"].clone()).unwrap();
        says((run.show_notification)(input));
    }
    if ran["move"].is_object() {
        let request = MoveRequest {
            column: ran["move"]["column"].as_str().map(str::to_owned),
            message: ran["move"]["message"].as_str().map(str::to_owned),
            reason: "Why".to_owned(),
            run_id: "run".to_owned(),
        };
        says((run.move_task)(request).await.map(drop));
    }
    let failures = ran["failures"].as_array().into_iter().flatten();
    let failures: Vec<AutomationRunOutcome> = failures
        .map(|failure| {
            let id = failure["id"].as_str().unwrap();
            AutomationRunOutcome {
                run_id: format!("run-{id}"),
                automation_id: id.to_owned(),
                name: format!("Row {id}"),
                r#type: OrUnknown::Known(AutomationType::Webhook),
                column_name: run.subject.column.name.clone(),
                status: AutomationRunStatus::Failed,
                detail: failure["detail"].as_str().unwrap().to_owned(),
            }
        })
        .collect();
    AutomationRunSummary {
        outcomes: failures.clone(),
        failures,
        held_move_row_id: ran["heldMove"].as_str().map(str::to_owned),
        ..AutomationRunSummary::default()
    }
}

impl ColumnEngine for TestEngine {
    fn check(
        &self,
        check: EngineCheck,
    ) -> LocalBoxFuture<'static, Result<ConditionCheckOutcome, Failure>> {
        let rows = check.rows.iter().map(
            |row| json!({ "automationId": row.id, "name": row.name, "condition": row.condition }),
        );
        let rows: Vec<Value> = rows
            .chain(check.extra.iter().map(|row| json!(row)))
            .collect();
        let (task, column) = (&check.subject.task.id, &check.subject.column.name);
        let asked = [
            json!(task),
            json!(column),
            json!("turn_end"),
            json!(check.agent_reply),
            json!(rows),
        ];
        let answer = self.0.ask("check", asked, Some(check.signal));
        Box::pin(async move {
            let answer = answer.await?;
            Ok(outcome_of(&if answer.is_null() {
                json!({ "ok": false, "cause": "unavailable", "reason": "No agent." })
            } else {
                answer
            }))
        })
    }

    fn run(
        &self,
        run: EngineRun,
    ) -> LocalBoxFuture<'static, Result<AutomationRunSummary, Failure>> {
        let mut ids: Vec<&String> = run.only_ids.iter().collect();
        ids.sort();
        let given = json!({
            "ids": ids, "reply": run.agent_reply, "user": run.user_message.as_ref().map(read_json),
            "reports": run.reports_user_messages, "answers": run.condition_answers,
            "unavailable": run.condition_unavailable_reason, "call": run.condition_unavailable_call_id,
            "hold": run.hold_moves, "release": run.release_held_moves,
        });
        let (task, column) = (&run.subject.task.id, &run.subject.column.name);
        let asked = [json!(task), json!(column), json!("turn_end"), given];
        let answer = self.0.ask("run", asked, Some(run.signal.clone()));
        let bench = self.1.clone();
        Box::pin(async move { Ok(run_group(answer.await?, run, bench).await) })
    }
}

struct TestHost {
    app: Rc<turn_ends::App>,
    bench: Rc<Bench>,
    failures: AutomationFailureNotices,
}

impl TurnEndHost for TestHost {
    fn project_path(&self, project_id: &str) -> Result<Option<String>, Failure> {
        Ok((project_id == "project").then(|| "/repo".to_owned()))
    }

    /// Without the Board Profile, which another task ports.
    fn plan_exit_target(
        &self,
        _: &str,
        _: Option<&str>,
        task: &Task,
        from_swimlane_id: &str,
    ) -> Result<Option<String>, Failure> {
        let columns = SwimlaneRepository::new(&self.app.inner.database, &*self.bench);
        if let Some(route) = route_of(task) {
            let columns = columns.list_home()?;
            return Ok(next_on_route(&columns, route, from_swimlane_id).map(|next| next.id.clone()));
        }
        let from = columns.get_by_id(from_swimlane_id)?;
        Ok(from.and_then(|column| column.plan_exit_target_id))
    }

    fn on_progress(&self, task_id: &str) -> OnProgress {
        let (bench, task_id) = (self.bench.clone(), task_id.to_owned());
        Rc::new(move |phase| bench.log(json!(["send", "task:spawnProgress", task_id, phase])))
    }

    fn clear_progress(&self, task_id: &str) {
        self.bench
            .log(json!(["send", "task:spawnProgress", task_id, null]));
    }

    fn report_failures(
        &self,
        summary: &AutomationRunSummary,
        task: &Task,
        project_id: &str,
        trigger: AutomationTrigger,
    ) {
        for failure in &summary.failures {
            let is_refused = failure
                .r#type
                .known()
                .is_some_and(|kind| is_exit_agent_row(Some(trigger), kind));
            let told = AutomationRunFailure {
                run_id: failure.run_id.clone(),
                automation_id: failure.automation_id.clone(),
                automation_name: failure.name.clone(),
                column_name: failure.column_name.clone(),
                task_id: task.id.clone(),
                task_title: task.title.clone(),
                project_id: project_id.to_owned(),
                status: AutomationRunFailureStatus::Failed,
                detail: Some(failure.detail.clone()),
                run_again_offered: is_refused.then_some(false),
            };
            self.failures
                .notify(Some(&*self.bench), Some(project_id), &told);
        }
    }
}

pub(super) struct App {
    pub(super) inner: Rc<turn_ends::App>,
    pub(super) runner: Rc<TurnEndRunner>,
}

pub(super) fn turn_with(changes: &Value) -> EndedTaskTurn {
    let text = |name: &str| changes[name].as_str().map(str::to_owned);
    let or = |name: &str, usual: &str| text(name).unwrap_or_else(|| usual.to_owned());
    EndedTaskTurn {
        session_id: or("sessionId", "session"),
        task_id: or("taskId", "task"),
        project_id: or("projectId", "project"),
        agent_session_id: Some("conversation".to_owned()),
        isolated_swimlane_id: text("isolatedSwimlaneId"),
        turn_started_at: changes["turnStartedAt"].as_f64(),
        work_serial: changes["workSerial"].as_f64().unwrap_or(1.0),
        transcript_anchor: anchor_of(&changes["transcriptAnchor"]),
    }
}

pub(super) fn resumed(resumed_by: SessionResumer) -> ResumedSession {
    ResumedSession {
        session_id: "session".to_owned(),
        task_id: "task".to_owned(),
        project_id: "project".to_owned(),
        agent_session_id: Some("conversation".to_owned()),
        isolated_swimlane_id: None,
        work_serial: 1.0,
        resumed_by,
    }
}

impl App {
    pub(super) fn new(bench: &Rc<Bench>, world: World) -> Self {
        let inner = Rc::new(turn_ends::App::new(bench, world));
        let paused = query(
            &inner.inner.database,
            "SELECT id FROM workflows WHERE state = 'paused'",
        );
        inner.workflow.is_paused.set(paused != json!([]));
        let terminal = inner.inner.terminal.clone();
        let host = TestHost {
            app: inner.clone(),
            bench: bench.clone(),
            failures: AutomationFailureNotices::new(bench.timers.clone()),
        };
        let webhook = adapters::WebhookAdapter {
            webhooks: Rc::new(terminal.parts.clone()),
        };
        let mut registry = AutomationRegistry::new();
        registry
            .register(Rc::new(adapters::SendMessageAdapter))
            .unwrap();
        registry
            .register(Rc::new(adapters::MoveToColumnAdapter))
            .unwrap();
        registry
            .register(Rc::new(adapters::LegacySpawnAgentAdapter))
            .unwrap();
        registry.register(Rc::new(webhook)).unwrap();
        let runner = TurnEndRunner::new(TurnEndParts {
            sessions: terminal.clone(),
            moves: inner.moves.clone(),
            carried: inner.carried.clone(),
            typed: inner.typed.clone(),
            abandoned: inner.inner.abandoned.clone(),
            stopped: Rc::new(StoppedMarks {
                databases: Rc::new(TestDatabases(inner.inner.database.clone())),
                stamps: Rc::new(TestStamps::default()),
                tasks: bench.clone(),
            }),
            registry: Rc::new(registry),
            engine: Rc::new(TestEngine(terminal.parts.clone(), bench.clone())),
            notices: Rc::new(NoticeLog(bench.clone())),
            host: Rc::new(host),
            reports: Rc::new(terminal.parts.clone()),
            failure_log: Rc::new(NoFailures),
        });
        Self { inner, runner }
    }

    pub(super) fn terminal(&self) -> &Rc<Terminal> {
        &self.inner.inner.terminal
    }

    pub(super) fn activity(&self, session_id: &str, state: &str) {
        self.terminal().activity(session_id, state);
        let state = ActivityState::from_text(state).unwrap();
        self.runner.activity_changed(session_id, state);
    }

    pub(super) fn event(&self, kind: &str, detail: Option<&str>) {
        let mut event = json!({ "ts": 0, "type": kind });
        if let Some(detail) = detail {
            event["detail"] = json!(detail);
        }
        let event: SessionEvent = serde_json::from_value(event).unwrap();
        self.runner.event("session", &event);
    }

    fn call(&self, method: &str, values: &Values<'_>) -> Answer {
        let runner = &self.runner;
        let rows = |sql: &str| Answer::Now(Ok(query(&self.inner.inner.database, sql)));
        match method {
            "ended" => {
                let changes: Value = values.get(0);
                runner.turn_ended(turn_with(&changes), changes["heldReported"] == json!(true));
            }
            "ended-held" => runner.turn_held(turn_with(&values.get(0))),
            "anchored" => runner.turn_anchored(TurnAnchored {
                session_id: "session".to_owned(),
                task_id: "task".to_owned(),
                project_id: "project".to_owned(),
                anchor: anchor_of(&values.get(0)),
                turn_started_at: values.get(1),
            }),
            "resumed" => runner.session_resumed(resumed(SessionResumer::User)),
            "event" => self.event(&values.text(0), values.get::<Option<String>>(1).as_deref()),
            "activity" => self.activity(&values.text(0), &values.text(1)),
            "removed" => runner.session_removed("session"),
            "recap" => self
                .inner
                .inner
                .recaps
                .mark("session", recap_kind(&values.text(0))),
            "supersede" => self.inner.inner.passes.supersede("task", false),
            "own-call" => self.terminal().is_in_own_call.set(values.get(0)),
            "runs" => {
                return rows(
                    "SELECT automation_id, type, trigger, status, detail, background_call_id FROM automation_runs
                     ORDER BY rowid",
                );
            }
            "turn-row" => return rows("SELECT open_turn, carried_owner_turn FROM sessions"),
            _ => {
                let answer = self.inner.inner.call_terminal(method, values);
                if method == "emit" && values.text(0) == "session-removed" {
                    runner.session_removed(&values.text(1));
                }
                return answer.unwrap_or_else(|| panic!("no method {method}"));
            }
        }
        Answer::Nothing
    }
}

#[test]
fn a_turn_that_no_row_is_for_runs_nothing() {
    replay("turn-end-guards", App::new, App::call);
}

#[test]
fn a_turn_from_before_the_visit_is_carried_in() {
    replay("turn-end-visits", App::new, App::call);
}

#[test]
fn a_columns_rows_run_at_a_turn_end() {
    replay("turn-end-rows", App::new, App::call);
}

#[test]
fn a_task_that_stopped_is_marked() {
    replay("turn-end-stops", App::new, App::call);
}

#[test]
fn a_pass_waits_for_the_agent_to_be_quiet() {
    replay("turn-end-waits", App::new, App::call);
}

#[test]
fn a_turn_left_for_newer_work_is_judged_when_that_work_says_nothing() {
    replay("turn-end-reclaims", App::new, App::call);
}

/// Somebody who asks why a column's messages did not go out finds it in the log.
#[test]
fn says_in_the_log_why_a_turn_end_ran_nothing() {
    kangentic_port_fixtures::keep_every_line();
    let lines = super::held::Lines::default();
    let _listening = tracing::subscriber::set_default(lines.clone());
    for fixture in [
        "turn-end-guards",
        "turn-end-visits",
        "turn-end-rows",
        "turn-end-stops",
        "turn-end-waits",
        "turn-end-reclaims",
        "turn-end-recaps",
    ] {
        replay(fixture, App::new, App::call);
    }
    for part in [
        "[turn-end] Skipped a carried-in turn for task ",
        ": the agent's reply ends on Needs owner.",
        "[turn-end] Skipped the recap turn for task ",
        "[turn-end] Gave up waiting for task ",
    ] {
        assert!(lines.say(part), "no line says: {part}");
    }
}

#[test]
fn a_recap_is_no_turn_of_the_users() {
    replay("turn-end-recaps", App::new, App::call);
}
