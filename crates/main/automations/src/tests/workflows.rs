//! What the workflows of `kangentic-workflows` ask of this crate. The names and errors of the two differ, and
//! so do their signals.

use std::cell::RefCell;
use std::rc::Rc;

use kangentic_db_repositories::{AutomationRunRepository, SwimlaneRepository};
use kangentic_shared_types::{AppConfig, ColumnAutomation};
use kangentic_workflows::agent::agent_app::{Background, Settings};
use kangentic_workflows::app::{AutomationRules, Deliveries};
use kangentic_workflows::turn::turn_app::{
    ConditionAnswers, ConditionGap, ConditionGapCause, ConditionQuestion, Judge, Nudge, Nudges,
    Replies, StepQuestions, UndeliveredNudge, UnreadReply,
};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::agent;
use super::bench::Bench;
use super::messages::World;
use super::runs::query;
use super::turn_ends::App;
use crate::MoveMessageOutcome;
use crate::runner::abort::AbortController;
use crate::turn_end::{MoveFollowUp, Tracked};
use crate::workflows::{AgentDeliveries, RecoveryMessages, RowRules, StepJudge};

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
        verifiers: app.verifiers.clone(),
    })
}

/// Nudges the task's agent, and hands back what came of it.
fn nudge(
    bench: &Rc<Bench>,
    app: &App,
    token: &CancellationToken,
) -> Seen<Result<(), UndeliveredNudge>> {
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
    let tracked = app
        .inner
        .passes
        .track_follow_up("task", &controller, follow_up);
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
    assert_eq!(
        json!(kinds),
        json!(["superseded", "sent-by-recovery", "held"])
    );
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

    let sending = AbortController::new();
    assert!(!deliveries.has_pending_message("task") && !deliveries.has_pending_submit("task"));
    let delivery = app.inner.passes.track_delivery("task", &sending);
    assert!(deliveries.has_pending_message("task") && !deliveries.has_pending_submit("task"));
    drop(delivery);
    app.inner.terminal.set_keys_pending("task", true);
    assert!(!deliveries.has_pending_message("task") && deliveries.has_pending_submit("task"));
}

#[test]
fn a_nudge_is_verified_as_its_agents_messages_are() {
    let bench = Bench::new();
    let app = App::new(&bench, world(&json!({})));
    app.verifiers.has_one.set(true);
    let messages = messages_of(&app);
    bench.spawn(Box::pin(async move {
        let nudge = Nudge {
            project_id: "project",
            task_id: "task",
            session_id: "session",
            message: "Carry on.",
            agent: Some("codex"),
            quiet_give_up_ms: 15_000.0,
        };
        drop(messages.deliver(nudge, &CancellationToken::new()).await);
    }));
    settle(&bench);
    assert_eq!(
        app.verifiers.asked.take(),
        [json!(["project", "codex", "task"])]
    );
    assert_eq!(app.inner.terminal.verified.take(), [true]);
}

fn rule(changes: &Value) -> ColumnAutomation {
    let mut row = json!({
        "id": "row", "swimlane_id": "column", "name": "Row", "type": "webhook", "trigger": "turn_end",
        "position": 0, "enabled": true, "config": {}, "condition": null, "final_line": null, "text_match_source": "agent", "filter": null,
        "max_runs": null, "created_at": "t", "updated_at": "t",
    });
    row.as_object_mut()
        .unwrap()
        .extend(changes.as_object().unwrap().clone());
    serde_json::from_value(row).unwrap()
}

/// `rules.rs` has the rules themselves. This is that each is asked for by its own name.
#[test]
fn the_workflows_ask_the_rules_of_a_row() {
    let bench = Bench::new();
    let app = App::new(&bench, world(&json!({})));
    let rules: &dyn AutomationRules = &RowRules;
    let (line, condition) = (
        rule(&json!({ "final_line": "Done" })),
        rule(&json!({ "condition": "Is it?" })),
    );
    assert!(rules.has_final_line(&line) && !rules.has_final_line(&condition));
    assert!(rules.has_condition(&condition) && !rules.has_condition(&line));

    let runs = AutomationRunRepository::new(&app.inner.database, &*bench);
    for (max_runs, is_spent) in [(json!(0), true), (json!(1), false), (Value::Null, false)] {
        let row = rule(&json!({ "max_runs": max_runs }));
        assert_eq!(
            rules.is_frequency_spent(&row, &runs, "task").unwrap(),
            is_spent
        );
    }

    let columns = SwimlaneRepository::new(&app.inner.database, &*bench)
        .list_home()
        .unwrap();
    let from = &columns[0].id;
    let found = rules.resolve_move_target(&columns, from, Some("Testing"), None);
    assert_eq!(found.unwrap().name, "Testing");
    assert!(
        rules
            .resolve_move_target(&columns, from, Some("Nowhere"), None)
            .is_err()
    );
}

#[test]
fn a_reply_that_cannot_be_read_is_not_one_that_is_missing() {
    let said = json!({ "text": "Done", "uuid": "u", "ts": 5 });
    let replies = json!({ "reply": [{ "value": said }, {}, { "fails": "broken" }] });
    let bench = Bench::new();
    let sql =
        "INSERT INTO sessions (id, task_id, session_type, agent_session_id, command, cwd, status, started_at)
               VALUES ('session', 'task', 'claude_agent', 'conversation', 'c', '/', 'running', 't')";
    let world = json!({ "sessions": { "session": {} }, "replies": replies, "sql": [sql] });
    let app = App::new(&bench, serde_json::from_value(world).unwrap());
    let texts = Rc::<RefCell<Vec<_>>>::default();
    let (seen, reader) = (texts.clone(), app.reader.clone());
    bench.spawn(Box::pin(async move {
        for _ in 0..3 {
            let turn = super::runner::turn_with(&json!({}));
            let reply = Replies::final_reply(&*reader, &turn).await;
            seen.borrow_mut()
                .push(reply.map(|reply| reply.map(|reply| reply.text)));
        }
    }));
    bench.settle();
    let expected = [Ok(Some("Done".to_owned())), Ok(None), Err(UnreadReply)];
    assert_eq!(texts.take(), expected);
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
        assert_eq!(
            answers.answers["step"].reason.as_deref(),
            Some("It says so.")
        );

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

#[test]
fn a_judge_says_whether_there_is_an_agent_or_it_failed() {
    let bench = Bench::new();
    let none: agent::World =
        serde_json::from_value(json!({ "agents": [], "automation": { "agent": "fake" } })).unwrap();
    let agents = agent::app(&bench, none);
    let gap = judge(&bench, &agents, None, &CancellationToken::new());
    let gap = gap.take().unwrap().unwrap_err();
    assert_eq!(
        (gap.cause, gap.call_id),
        (ConditionGapCause::Unavailable, None)
    );

    let bench = Bench::new();
    let agents = agent::app(&bench, agent::World::default());
    let gap = judge(&bench, &agents, None, &CancellationToken::new());
    agents.fail("It fell over");
    bench.settle();
    let gap = gap.take().unwrap().unwrap_err();
    assert_eq!(gap.cause, ConditionGapCause::Failed);
    assert!(gap.reason.ends_with("It fell over") && gap.call_id.is_some());
}

#[test]
fn a_judge_says_what_is_missing_with_the_settings_of_the_project() {
    let missing = json!({ "agents": [], "automation": { "agent": "fake" } });
    let broken = json!({ "agents": [{ "detect": ["fails"] }] });
    for (world, project_path, asked, cause) in [
        (json!({}), Some("/repo"), json!("/repo"), None),
        (
            missing,
            None,
            Value::Null,
            Some(ConditionGapCause::Unavailable),
        ),
        (
            broken,
            Some(""),
            Value::Null,
            Some(ConditionGapCause::Failed),
        ),
    ] {
        let bench = Bench::new();
        let agents = agent::app(&bench, serde_json::from_value(world).unwrap());
        let judge = StepJudge {
            checks: agents.checks.clone(),
            settings: Rc::new(ProjectSettings(bench.clone(), agents.config.clone())),
        };
        let seen = Seen::default();
        let outcome = Rc::clone(&seen);
        bench.spawn(Box::pin(async move {
            *outcome.borrow_mut() = Some(judge.gap(project_path).await);
        }));
        bench.settle();
        assert_eq!(seen.take().unwrap(), cause);
        let events = bench.events();
        assert_eq!(events[0], json!(["settings", asked]));
        assert!(!events.iter().any(|event| event[0] == "ask"), "{events:?}");
    }
}
