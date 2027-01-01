//! A message that is typed into an agent's terminal: which session gets it, when, and what its sender hears. The
//! terminals are fakes. The scheduler is the real one.

use std::cell::RefCell;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::{SystemClock, Timers};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_automations::AbortController;
use kangentic_automations::app::{InjectionOutcome, InjectionReport};
use kangentic_automations::turn_end::turn_app::{
    AgentMessage, KeyScheduler as _, KeysIdle, OnReport,
};
use kangentic_pty_lifecycle::terminal_submit::{
    self, InjectionCommand, SubmitKeystrokesOptions, SubmitKeystrokesResult,
};
use kangentic_shared_types::{ActivityState, AutoCommandMode, SessionStatus};
use kangentic_transition_engine::main_thread::{Listening, MainThread};
use kangentic_transition_engine::messages::keystrokes::Keystrokes;
use kangentic_transition_engine::messages::terminal_submit_scheduler::{
    SchedulerSessions, StatusListener, TerminalSubmitScheduler,
};
use kangentic_transition_engine::messages::turn_completion::{
    ActivityListener, SessionListener, TurnSessions,
};
use tokio::task::LocalSet;
use tokio_util::sync::CancellationToken;

use super::*;
use kangentic_pty_session_access::typing::LiveKeys;

/// Every session runs and is in the middle of a turn, but for the one named `gone`.
struct BusySessions;

impl TurnSessions for BusySessions {
    fn activity(&self, _session_id: &str) -> Option<ActivityState> {
        Some(ActivityState::Thinking)
    }

    fn is_turn_held_by_background_work(&self, _session_id: &str) -> bool {
        false
    }

    fn on_activity(&self, _listener: ActivityListener) -> Listening {
        Box::new(())
    }

    fn on_output_seen(&self, _listener: SessionListener) -> Listening {
        Box::new(())
    }

    fn on_exit(&self, _listener: SessionListener) -> Listening {
        Box::new(())
    }
}

impl SchedulerSessions for BusySessions {
    fn status(&self, session_id: &str) -> Option<SessionStatus> {
        (session_id != "gone").then_some(SessionStatus::Running)
    }

    fn is_agent_launching(&self, _session_id: &str) -> bool {
        false
    }

    fn await_agent_launched(
        &self,
        _session_id: &str,
        _timeout: Duration,
        _signal: CancellationToken,
    ) -> LocalBoxFuture<'static, bool> {
        Box::pin(async { true })
    }

    fn read_pending_draft(
        &self,
        _session_id: &str,
    ) -> LocalBoxFuture<'static, std::result::Result<Option<String>, Caught>> {
        Box::pin(async { Ok(None) })
    }

    fn on_session_changed(&self, _listener: StatusListener) -> Listening {
        Box::new(())
    }
}

/// How the typing of a message ends.
#[derive(Clone, Copy)]
enum Ends {
    Confirmed,
    AtPermissionPrompt,
    Never,
}

/// Notes the session and the text of each message that is typed.
struct Terminals {
    ends: Ends,
    typed: RefCell<Vec<(String, String)>>,
}

impl Keystrokes for Terminals {
    fn submit_keystrokes(
        &self,
        session_id: &str,
        commands: Vec<InjectionCommand>,
        _options: SubmitKeystrokesOptions,
    ) -> LocalBoxFuture<'static, std::result::Result<SubmitKeystrokesResult, Caught>> {
        for command in commands {
            let typed = (session_id.to_owned(), command.text);
            self.typed.borrow_mut().push(typed);
        }
        let ends = self.ends;
        Box::pin(async move {
            if matches!(ends, Ends::Never) {
                std::future::pending::<()>().await;
            }
            Ok(SubmitKeystrokesResult {
                outcome: terminal_submit::InjectionOutcome::Confirmed,
                unconfirmed_commands: Vec::new(),
                deliveries: Vec::new(),
                discarded_draft: None,
                interrupted_turn: false,
                held_by: None,
                reached_permission_prompt: matches!(ends, Ends::AtPermissionPrompt),
            })
        })
    }
}

struct Typing {
    keys: LiveKeys,
    terminals: Rc<Terminals>,
    reports: Rc<RefCell<Vec<InjectionReport>>>,
}

impl Typing {
    fn that(ends: Ends) -> Self {
        let main = MainThread {
            timers: Rc::new(Timers::new(Rc::new(SystemClock::default()))),
            spawn: Rc::new(|work: LocalBoxFuture<'static, ()>| {
                tokio::task::spawn_local(work);
            }),
        };
        let terminals = Rc::new(Terminals {
            ends,
            typed: RefCell::default(),
        });
        let scheduler =
            TerminalSubmitScheduler::new(main, Rc::new(BusySessions), terminals.clone());
        Self {
            keys: LiveKeys { scheduler },
            terminals,
            reports: Rc::default(),
        }
    }

    fn schedule(&self, message: AgentMessage) {
        let reports = Rc::clone(&self.reports);
        let on_report: OnReport = Box::new(move |report: &InjectionReport| {
            reports.borrow_mut().push(report.clone());
        });
        self.keys.schedule(message, on_report);
    }

    /// Waits until this many senders have heard what became of their messages.
    async fn until_reported(&self, count: usize) {
        let reported = async {
            while self.reports.borrow().len() < count {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let waited = tokio::time::timeout(Duration::from_secs(30), reported).await;
        assert!(waited.is_ok(), "nobody hears what became of the message");
    }
}

/// A message to the task's agent, which runs in this session.
fn message_to(task_id: &str, session_id: &str) -> AgentMessage {
    AgentMessage {
        task_id: task_id.to_owned(),
        session_id: session_id.to_owned(),
        message: format!("Go on with {task_id}"),
        mode: AutoCommandMode::Immediate,
        verifier: None,
        freshly_spawned: false,
    }
}

fn typed(session_id: &str, text: &str) -> (String, String) {
    (session_id.to_owned(), text.to_owned())
}

#[tokio::test]
async fn a_message_is_typed_into_the_session_it_names_and_its_sender_hears_once() {
    let works = async {
        let typing = Typing::that(Ends::Confirmed);
        typing.schedule(message_to("lid", "terminal"));
        typing.until_reported(1).await;
        let expected = [typed("terminal", "Go on with lid")];
        assert_eq!(*typing.terminals.typed.borrow(), expected);
        let expected = InjectionReport {
            session_id: "terminal".to_owned(),
            outcome: InjectionOutcome::Confirmed,
            reason: None,
            may_have_reached_agent: true,
        };
        assert_eq!(*typing.reports.borrow(), [expected]);
    };
    LocalSet::new().run_until(works).await;
}

#[tokio::test]
async fn a_message_to_a_session_that_is_gone_is_told_as_not_sent() {
    let works = async {
        let typing = Typing::that(Ends::Confirmed);
        typing.schedule(message_to("lid", "gone"));
        let expected = InjectionReport {
            session_id: "gone".to_owned(),
            outcome: InjectionOutcome::Failed,
            reason: Some("The session was no longer running.".to_owned()),
            may_have_reached_agent: false,
        };
        assert_eq!(*typing.reports.borrow(), [expected]);
        assert!(typing.terminals.typed.borrow().is_empty());
    };
    LocalSet::new().run_until(works).await;
}

/// The two that wait were first, so they would be typed before the third if they did not wait.
#[tokio::test]
async fn a_message_waits_for_an_agent_that_starts_and_for_the_end_of_a_turn() {
    let works = async {
        let typing = Typing::that(Ends::Confirmed);
        typing.schedule(AgentMessage {
            freshly_spawned: true,
            ..message_to("starting", "first")
        });
        typing.schedule(AgentMessage {
            mode: AutoCommandMode::Deferred,
            ..message_to("busy", "second")
        });
        typing.schedule(message_to("lid", "third"));
        typing.until_reported(1).await;
        let expected = [typed("third", "Go on with lid")];
        assert_eq!(*typing.terminals.typed.borrow(), expected);
        assert!(typing.keys.has_pending("starting"));
        assert!(typing.keys.has_pending("busy"));
    };
    LocalSet::new().run_until(works).await;
}

#[tokio::test]
async fn who_waits_for_a_message_hears_why_the_agent_may_not_have_it() {
    let works = async {
        let controller = AbortController::new();
        let sent = async |ends: Ends| {
            let typing = Typing::that(ends);
            let message = message_to("lid", "terminal");
            let sending = typing
                .keys
                .deliver(message, controller.signal(), "The time is up.");
            if matches!(ends, Ends::Never) {
                controller.abort();
            }
            let sent = tokio::time::timeout(Duration::from_secs(30), sending).await;
            assert!(sent.is_ok(), "whoever waits never hears");
            sent.unwrap().map_err(|error| error.to_string())
        };
        assert_eq!(sent(Ends::Confirmed).await, Ok(()));
        let prompt = "The keys reached a permission prompt, so they may have answered it.";
        assert_eq!(sent(Ends::AtPermissionPrompt).await, Err(prompt.to_owned()));
        // The last one, because the signal stays aborted.
        assert_eq!(sent(Ends::Never).await, Err("The time is up.".to_owned()));
    };
    LocalSet::new().run_until(works).await;
}

#[tokio::test]
async fn a_wait_for_the_keys_of_a_task_says_how_it_ended() {
    let works = async {
        let typing = Typing::that(Ends::Never);
        let controller = AbortController::new();
        let idle = |task_id: &str, timeout_ms: f64| {
            typing.keys.idle(task_id, timeout_ms, controller.signal())
        };
        typing.schedule(message_to("lid", "terminal"));
        assert_eq!(idle("another", 60_000.0).await, KeysIdle::Idle);
        assert_eq!(idle("lid", 0.0).await, KeysIdle::Timeout);
        // The wait hears a signal that is aborted after it began.
        let waiting = idle("lid", 60_000.0);
        controller.abort();
        assert_eq!(waiting.await, KeysIdle::Aborted);
    };
    LocalSet::new().run_until(works).await;
}
