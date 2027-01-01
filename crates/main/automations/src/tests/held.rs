//! What becomes of a held message when something goes wrong on its way, and what the log says of it.

use std::future::Future;
use std::pin::pin;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use kangentic_db_repositories::TaskRepository;
use kangentic_shared_types::AutoCommandMode;
use serde_json::json;

use super::bench::Bench;
use super::messages::{App, World};
use super::runs::report_of;
use super::terminal::SessionMembers;
use crate::held_messages::{HoldOutcome, HoldTaskMessage};
use crate::runner::abort::AbortController;
use crate::turn_end::WaitedMessage;
use crate::turn_end::turn_app::AgentMessage;

/// The messages of the log of one thread.
#[derive(Clone, Default)]
pub(super) struct Lines(Arc<Mutex<Vec<String>>>);

impl Lines {
    pub(super) fn say(&self, part: &str) -> bool {
        self.0
            .lock()
            .unwrap()
            .iter()
            .any(|line| line.contains(part))
    }
}

impl tracing::field::Visit for Lines {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.0.lock().unwrap().push(format!("{value:?}"));
        }
    }
}

impl tracing::Subscriber for Lines {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        event.record(&mut self.clone());
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

fn app() -> App {
    App::new(&Bench::new(), World::default())
}

fn input(message: &str) -> HoldTaskMessage {
    HoldTaskMessage {
        project_id: "project".to_owned(),
        task_id: "task".to_owned(),
        message: message.to_owned(),
        ..HoldTaskMessage::default()
    }
}

/// The task's agent, which runs unless the members say something else.
fn agent(app: &App, is_starting: bool) {
    let members = SessionMembers::from_iter([("starting".to_owned(), json!(is_starting))]);
    app.terminal.change("session", members);
}

#[test]
fn a_message_that_the_last_check_turns_down_is_not_held() {
    let app = app();
    let admit = || Some("The sender is gone.".to_owned());
    let outcome = app.held.hold(&input("Retry"), Some(&admit)).unwrap();
    assert_eq!(
        outcome,
        HoldOutcome::Refused {
            error: "The sender is gone.".to_owned()
        }
    );
    assert!(app.held.claim("project", "task").is_none());
}

#[test]
fn a_listener_that_was_taken_away_is_let_go() {
    let app = app();
    let kept = Rc::new(());
    let in_listener = Rc::clone(&kept);
    let take_away = app.held.on_paste_entered(Rc::new(move |_, _| {
        let _held = &in_listener;
    }));
    assert_eq!(Rc::strong_count(&kept), 2);
    take_away();
    assert_eq!(Rc::strong_count(&kept), 1);
}

#[test]
fn a_message_that_is_cleared_on_its_way_does_not_come_back() {
    let app = app();
    app.held.hold(&input("Retry"), None).unwrap();
    let claim = app.held.claim("project", "task").unwrap();
    app.held.clear("project", "task");
    claim.release(false);
    assert!(app.held.claim("project", "task").is_none());
}

/// An agent that never started got nothing, also when nobody can say how its launch ended.
#[test]
fn a_message_of_a_launch_that_cannot_be_read_waits_for_the_next_agent() {
    kangentic_port_fixtures::keep_every_line();
    let lines = Lines::default();
    let _listening = tracing::subscriber::set_default(lines.clone());
    let app = app();
    app.held.hold(&input("Retry"), None).unwrap();
    agent(&app, true);
    let claim = app.held.claim("project", "task").unwrap();
    app.held.commit_when_session_runs(&claim, "session");
    assert!(!claim.is_settled());
    app.database
        .execute_batch("ALTER TABLE sessions RENAME TO elsewhere")
        .unwrap();
    app.terminal.set("session", "status", "gone");
    app.held.session_gone("session");
    assert!(app.held.claim("project", "task").is_some());
    assert!(lines.say("[held-messages] Could not read the launch of task task: "));
}

#[test]
fn a_held_message_that_an_owed_prompt_already_says_is_not_sent_twice() {
    kangentic_port_fixtures::keep_every_line();
    let lines = Lines::default();
    let _listening = tracing::subscriber::set_default(lines.clone());
    let app = app();
    app.held.hold(&input("Retry"), None).unwrap();
    agent(&app, false);
    app.held
        .ride_replay("project", "task", "session", "Go on.\n\nRetry");
    assert!(app.held.claim("project", "task").is_none());
    assert!(
        lines.say("[held-messages] 1 held message(s) of task task ride its owed column message")
    );
}

#[test]
fn a_message_for_a_running_agent_is_handed_to_it_and_the_log_says_so() {
    kangentic_port_fixtures::keep_every_line();
    let lines = Lines::default();
    let _listening = tracing::subscriber::set_default(lines.clone());
    let app = app();
    agent(&app, false);
    app.held.hold(&input("Retry"), None).unwrap();
    assert!(app.held.claim("project", "task").is_none());
    assert!(lines.say("[held-messages] Handing 1 held message(s) to the live agent of task task"));
}

/// The first message of an agent that never started is too long to keep: the log says why it is gone.
#[test]
fn an_opening_that_cannot_be_held_is_named_in_the_log() {
    kangentic_port_fixtures::keep_every_line();
    let lines = Lines::default();
    let _listening = tracing::subscriber::set_default(lines.clone());
    let app = app();
    agent(&app, true);
    let report = report_of(&json!({
        "sessionId": "session", "outcome": "failed", "textReachedAgent": false
    }));
    let long = "a".repeat(20_001);
    app.held
        .hold_undelivered_opening(Some("project"), "task", &long, &report, true)
        .unwrap();
    assert!(app.held.claim("project", "task").is_none());
    assert!(lines.say(
        "[held-messages] A failed launch's opening was not held: The message is 20001 characters"
    ));
}

/// A held prompt of a task that is gone has no variables to fill in, so it stays as it was written.
#[test]
fn a_held_prompt_of_a_task_that_is_gone_is_left_as_written() {
    let app = app();
    let held = HoldTaskMessage {
        template: true,
        ..input("Look at {{title}}")
    };
    app.held.hold(&held, None).unwrap();
    app.database
        .execute_batch("PRAGMA foreign_keys = OFF; DELETE FROM tasks WHERE id = 'task'")
        .unwrap();
    let claim = app.held.claim("project", "task").unwrap();
    assert!(
        claim.text().contains("Look at {{title}}"),
        "{}",
        claim.text()
    );
}

/// A message whose move was called off between the end of the agent's turn and the paste stays unsent.
#[test]
fn a_message_that_is_called_off_after_the_turn_ended_is_not_pasted() {
    let bench = Bench::new();
    let app = App::new(&bench, World::default());
    agent(&app, false);
    let stop = AbortController::new();
    *app.terminal.stop_at_next_look.borrow_mut() = Some(stop.clone());
    let waited = WaitedMessage {
        message: AgentMessage {
            task_id: "task".to_owned(),
            session_id: "session".to_owned(),
            message: "Go\non".to_owned(),
            mode: AutoCommandMode::Immediate,
            verifier: None,
            freshly_spawned: false,
        },
        signal: stop.signal().clone(),
        always_waits_for_turn: true,
        abort_reason: "It was called off.",
        accept_held: false,
        idle_without_quiet_ms: None,
    };
    let mut delivery = pin!(app.messages.deliver_and_wait(waited));
    let mut context = Context::from_waker(Waker::noop());
    let mut answer = delivery.as_mut().poll(&mut context);
    for _ in 0..8 {
        if answer.is_ready() {
            break;
        }
        bench.settle();
        bench.tick(1_500.0);
        answer = delivery.as_mut().poll(&mut context);
    }
    let Poll::Ready(Err(refused)) = answer else {
        panic!("{answer:?}");
    };
    assert_eq!(refused.to_string(), "It was called off.");
    assert!(app.terminal.stop_at_next_look.borrow().is_none());
    let events = bench.events();
    assert!(
        !events.iter().any(|event| event[0] == "paste"),
        "{events:?}"
    );
}

/// Somebody who asks why an agent never heard of an edit finds it in the log.
#[test]
fn an_edit_note_that_is_not_held_is_named_in_the_log() {
    kangentic_port_fixtures::keep_every_line();
    let lines = Lines::default();
    let _listening = tracing::subscriber::set_default(lines.clone());
    let bench = Bench::new();
    let app = App::new(&bench, World::default());
    let task = TaskRepository::new(&app.database, &*bench)
        .get_by_id("task")
        .unwrap()
        .unwrap();

    // Too long to hold for an agent that is still starting.
    agent(&app, true);
    app.held
        .deliver_edit_note("project", &task, &"a".repeat(20_001))
        .unwrap();
    assert!(app.held.claim("project", "task").is_none());
    assert!(lines.say(&format!(
        "[held-messages] An edit note for task #{} was not held: The message is 20001 characters",
        task.display_id
    )));

    // The agent ends before the note is pasted, and then it cannot be written down either.
    agent(&app, false);
    app.held
        .deliver_edit_note("project", &task, "The title changed.")
        .unwrap();
    app.database
        .execute_batch("ALTER TABLE session_messages_sent RENAME TO elsewhere")
        .unwrap();
    app.terminal.set("session", "status", "gone");
    bench.settle();
    assert!(lines.say("[agent-message] Outcome handler threw for task task: "));
}
