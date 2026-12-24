//! What the workflows of `kangentic-workflow-core` ask of this crate. The names and errors of the two differ, and
//! so do their signals.

use std::cell::RefCell;
use std::rc::Rc;

use kangentic_db_repositories::SwimlaneRepository;
use kangentic_shared_types::AppConfig;
use kangentic_workflow_core::agent_app::{Background, Settings};
use kangentic_workflow_core::app::Deliveries;
use kangentic_workflow_core::turn_app::{
    ConditionAnswers, ConditionGap, ConditionGapCause, ConditionQuestion, Judge, Nudge, Nudges,
    StepQuestions, UndeliveredNudge,
};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::agent;
use super::bench::Bench;
use super::messages::World;
use super::runs::query;
use super::turn_ends::{App, NoVerifiers};
use crate::MoveMessageOutcome;
use crate::abort::AbortController;
use crate::turn_end::{MoveFollowUp, Tracked};
use crate::workflows::{AgentDeliveries, RecoveryMessages, StepJudge};

type Seen<T> = Rc<RefCell<Option<T>>>;

fn world(replies: &Value) -> World {
    serde_json::from_value(json!({ "sessions": { "session": {} }, "replies": replies })).unwrap()
}

/// Lets every wait for a quiet terminal end.
fn settle(bench: &Bench) {
    for _ in 0..3 {
        bench.settle();
        bench.tick(1_500.0);
    }
    bench.settle();
}

fn messages_of(app: &App) -> Rc<RecoveryMessages> {
    Rc::new(RecoveryMessages {
        moves: app.moves.clone(),
        verifiers: Rc::new(NoVerifiers),
    })
}

/// Nudges the task's agent, and hands back what came of it.
fn nudge(bench: &Rc<Bench>, app: &App, token: &CancellationToken) -> Seen<Result<(), UndeliveredNudge>> {
    let (messages, token, seen) = (messages_of(app), token.clone(), Seen::default());
    let outcome = Rc::clone(&seen);
    bench.spawn(Box::pin(async move {
        let nudge = Nudge {
            project_id: "project",
            task_id: "task",
            session_id: "session",
            message: "Carry on.\nThe tests still fail.",
            agent: Some("claude"),
            quiet_give_up_ms: 15_000.0,
        };
        let delivered = messages.deliver(nudge, &token).await;
        *outcome.borrow_mut() = Some(delivered);
    }));
    seen
}

#[test]
fn a_nudge_says_why_it_did_not_go_in() {
    let refused = |message: &str| json!({ "paste": [{ "fails": message, "code": "x" }] });
    let failed = UndeliveredNudge::Failed("The paste failed".to_owned());
    for (replies, expected) in [
        (json!({}), Ok(())),
        (
            refused("The keys reached a prompt"),
            Err(UndeliveredNudge::ReachedPermissionPrompt),
        ),
        (refused("The paste failed"), Err(failed)),
    ] {
        let bench = Bench::new();
        let app = App::new(&bench, world(&replies));
        let seen = nudge(&bench, &app, &CancellationToken::new());
        settle(&bench);
        let events = bench.events();
        assert_eq!(seen.take(), Some(expected), "{events:?}");
        assert!(events.iter().any(|event| event[0] == "paste"));
    }
}

#[test]
fn a_nudge_that_is_cancelled_pastes_nothing() {
    for is_cancelled_before in [true, false] {
        let bench = Bench::new();
        let app = App::new(&bench, world(&json!({})));
        let token = CancellationToken::new();
        if is_cancelled_before {
            token.cancel();
        }
        let seen = nudge(&bench, &app, &token);
        bench.settle();
        token.cancel();
        settle(&bench);
        let stopped = "The message was not delivered before the automation was stopped.".to_owned();
        assert_eq!(seen.take(), Some(Err(UndeliveredNudge::Failed(stopped))));
        assert!(!bench.events().iter().any(|event| event[0] == "paste"));
    }
}

/// A moved task whose message waits for its agent. What became of the message is written down.
fn follow_up(bench: &Rc<Bench>, app: &App) -> (Tracked, AbortController) {
    let (controller, log) = (AbortController::new(), bench.clone());
    let follow_up = MoveFollowUp {
        message: "Look at the tests.".to_owned(),
        report: Rc::new(move |outcome: &MoveMessageOutcome| log.log(json!(["became", outcome]))),
    };
    let tracked = app.inner.passes.track_follow_up("task", &controller, follow_up);
    (tracked, controller)
}

#[test]
fn recovery_takes_the_message_of_a_moved_task() {
    let bench = Bench::new();
    let app = App::new(&bench, world(&json!({})));
    let messages = messages_of(&app);
    let deliveries = AgentDeliveries {
        messages: app.inner.messages.clone(),
        is_starting: Rc::new(|task_id| task_id == "starting"),
    };
    assert!(deliveries.is_starting("starting") && !deliveries.is_starting("task"));
    assert!(!deliveries.has_move_follow_up("task"));
    assert!(messages.take_moved_message("task").is_none());

    let (_tracked, sending) = follow_up(&bench, &app);
    assert!(deliveries.has_move_follow_up("task"));
    let taken = messages.take_moved_message("task").unwrap();
    assert!(sending.signal().is_aborted());
    assert_eq!(taken.text(), "Look at the tests.");

    bench.events();
    taken.superseded();
    taken.sent_by_recovery();
    assert_eq!(taken.hold("project", "task"), Ok(()));
    let became: Vec<Value> = bench.events();
    let kinds: Vec<&Value> = became.iter().map(|event| &event[1]["kind"]).collect();
    assert_eq!(json!(kinds), json!(["superseded", "sent-by-recovery", "held"]));
    let held = query(
        &app.inner.database,
        "SELECT message, status FROM session_messages_sent",
    );
    assert_eq!(held.as_array().unwrap().len(), 1);

    assert!(taken.hold("project", "gone").is_err());
    assert_eq!(bench.events()[0][1]["kind"], "not-held");
}

#[test]
fn a_move_stops_what_the_last_turn_left() {
    let bench = Bench::new();
    let app = App::new(&bench, world(&json!({})));
    let deliveries = AgentDeliveries {
        messages: app.inner.messages.clone(),
        is_starting: Rc::new(|_| false),
    };
    let controller = AbortController::new();
    let _group = app.inner.passes.track_group("task", &controller);
    assert!(deliveries.has_turn_end_group("task"));
    deliveries.supersede_turn_end_work("task");
    assert!(controller.signal().is_aborted());
}

struct ProjectSettings(Rc<Bench>, Rc<AppConfig>);

impl Settings for ProjectSettings {
    fn effective(&self, project_path: &str) -> Rc<AppConfig> {
        self.0.log(json!(["settings", project_path]));
        self.1.clone()
    }

    fn global(&self) -> Rc<AppConfig> {
        self.0.log(json!(["settings", null]));
        self.1.clone()
    }

    fn default_base_branch(&self, _: &str) -> String {
        "main".to_owned()
    }
}

/// Asks the Automation agent one question about the task, and hands back what it said.
fn judge(
    bench: &Rc<Bench>,
    agents: &agent::TestApp,
    project_path: Option<&'static str>,
    token: &CancellationToken,
) -> Seen<Result<ConditionAnswers, ConditionGap>> {
    let app = App::new(bench, world(&json!({})));
    let (task, token, seen) = (app.task(), token.clone(), Seen::default());
    let columns = SwimlaneRepository::new(&app.inner.database, &**bench);
    let column = columns.get_by_id(&task.swimlane_id).unwrap().unwrap();
    let judge = StepJudge {
        checks: agents.checks.clone(),
        settings: Rc::new(ProjectSettings(bench.clone(), agents.config.clone())),
    };
    let outcome = Rc::clone(&seen);
    bench.spawn(Box::pin(async move {
        let rows = [ConditionQuestion {
            automation_id: "step".to_owned(),
            name: "Step".to_owned(),
            condition: "The work is done.".to_owned(),
        }];
        let questions = StepQuestions {
            project_id: "project",
            project_path,
            task: &task,
            column: &column,
            agent_reply: Some("All done."),
            rows: &rows,
        };
        let checked = judge.check(questions, &token).await;
        *outcome.borrow_mut() = Some(checked);
    }));
    bench.settle();
    seen
}

#[test]
fn the_automation_agent_judges_a_step_with_the_projects_settings() {
    for (project_path, asked) in [
        (Some("/repo"), json!("/repo")),
        (Some(""), Value::Null),
        (None, Value::Null),
    ] {
        let bench = Bench::new();
        let agents = agent::app(&bench, agent::World::default());
        let seen = judge(&bench, &agents, project_path, &CancellationToken::new());
        agents.answer("C1: yes - It says so.");
        bench.settle();
        let answers = seen.take().unwrap().unwrap();
        assert!(answers.answers["step"].met);
        assert_eq!(answers.answers["step"].reason.as_deref(), Some("It says so."));

        let events = bench.events();
        let of = |part: &str| events.iter().find(|event| event[0] == part).unwrap();
        assert_eq!(of("settings")[1], asked);
        let record = &of("record")[2];
        assert_eq!(
            (&record["job"], &record["taskId"]),
            (&json!("workflow_step"), &json!("task"))
        );
        assert_eq!(answers.call_id.as_deref(), record["id"].as_str());
    }
}

#[test]
fn a_judge_that_is_cancelled_says_that_it_was_stopped() {
    let bench = Bench::new();
    let agents = agent::app(&bench, agent::World::default());
    let token = CancellationToken::new();
    let seen = judge(&bench, &agents, None, &token);
    assert!(seen.borrow().is_none());
    token.cancel();
    bench.settle();
    let gap = seen.take().unwrap().unwrap_err();
    assert_eq!(gap.cause, ConditionGapCause::Stopped);
}
