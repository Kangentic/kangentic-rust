use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::Timers;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_pty_lifecycle::terminal_submit::{
    CommandDelivery, CommandVerifier, InjectionCommand, InjectionOutcome, SubmitKeystrokesOptions,
    SubmitKeystrokesResult,
};
use kangentic_shared_types::{ActivityState, Number, SessionStatus};
use kangentic_transition_engine::main_thread::Listening;
use kangentic_transition_engine::messages::keystrokes::Keystrokes;
use kangentic_transition_engine::messages::terminal_submit_scheduler::{
    EscalationHandler, ScheduleKeystrokesOptions, SchedulerSessions, StatusListener,
    TerminalSubmitScheduler,
};
use kangentic_transition_engine::messages::turn_completion::{
    ActivityListener, SessionListener, TurnCompletion, TurnCompletionOptions, TurnSessions,
    wait_for_turn_completion,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use super::cases;
use super::harness::{Event, Log, TestThread, Written, assert_written, now_of};
use super::prompts::command_json;

const TASK: &str = "task-1234567890";

fn read<T: DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).unwrap()
}

type OnActivity = dyn Fn(&str, ActivityState);
type OnStatus = dyn Fn(&str, &SessionStatus);

struct Sessions {
    log: Log,
    timers: Rc<Timers>,
    activity: RefCell<HashMap<String, ActivityState>>,
    status: RefCell<HashMap<String, SessionStatus>>,
    launching: RefCell<HashSet<String>>,
    launches: RefCell<HashMap<String, Vec<oneshot::Sender<bool>>>>,
    held: Cell<bool>,
    draft: RefCell<Option<String>>,
    on_activity: Event<OnActivity>,
    on_output_seen: Event<dyn Fn(&str)>,
    on_exit: Event<dyn Fn(&str)>,
    on_changed: Event<OnStatus>,
}

impl Sessions {
    fn new(log: &Log, timers: &Rc<Timers>) -> Rc<Self> {
        Rc::new(Self {
            log: log.clone(),
            timers: Rc::clone(timers),
            activity: RefCell::default(),
            status: RefCell::new([("session-1".to_owned(), SessionStatus::Running)].into()),
            launching: RefCell::default(),
            launches: RefCell::default(),
            held: Cell::new(false),
            draft: RefCell::default(),
            on_activity: Event::default(),
            on_output_seen: Event::default(),
            on_exit: Event::default(),
            on_changed: Event::default(),
        })
    }

    fn listening(&self) -> usize {
        self.on_activity.listeners().len()
            + self.on_output_seen.listeners().len()
            + self.on_exit.listeners().len()
            + self.on_changed.listeners().len()
    }

    fn emit(&self, event: &str, id: &str, value: &Value) {
        match event {
            "activity" => {
                let state: ActivityState = read(value);
                self.activity.borrow_mut().insert(id.to_owned(), state);
                self.on_activity
                    .listeners()
                    .iter()
                    .for_each(|listener| listener(id, state));
            }
            "session-changed" => {
                let status: SessionStatus = read(value);
                self.status.borrow_mut().insert(id.to_owned(), status);
                self.on_changed
                    .listeners()
                    .iter()
                    .for_each(|listener| listener(id, &status));
            }
            "output-seen" => self
                .on_output_seen
                .listeners()
                .iter()
                .for_each(|listener| listener(id)),
            _ => self
                .on_exit
                .listeners()
                .iter()
                .for_each(|listener| listener(id)),
        }
    }
}

impl TurnSessions for Sessions {
    fn activity(&self, session_id: &str) -> Option<ActivityState> {
        self.activity.borrow().get(session_id).copied()
    }

    fn is_turn_held_by_background_work(&self, _: &str) -> bool {
        self.held.get()
    }

    fn on_activity(&self, listener: ActivityListener) -> Listening {
        self.on_activity.listen(listener)
    }

    fn on_output_seen(&self, listener: SessionListener) -> Listening {
        self.on_output_seen.listen(listener)
    }

    fn on_exit(&self, listener: SessionListener) -> Listening {
        self.on_exit.listen(listener)
    }
}

impl SchedulerSessions for Sessions {
    fn status(&self, session_id: &str) -> Option<SessionStatus> {
        self.status.borrow().get(session_id).copied()
    }

    fn is_agent_launching(&self, session_id: &str) -> bool {
        self.launching.borrow().contains(session_id)
    }

    fn await_agent_launched(
        &self,
        session_id: &str,
        timeout: Duration,
        signal: CancellationToken,
    ) -> LocalBoxFuture<'static, bool> {
        let timeout = Number::from(u32::try_from(timeout.as_millis()).unwrap());
        let entry = json!([now_of(&self.timers), "await-launched", session_id, timeout]);
        self.log.push(entry);
        let (launched, answer) = oneshot::channel();
        let mut launches = self.launches.borrow_mut();
        launches
            .entry(session_id.to_owned())
            .or_default()
            .push(launched);
        let (log, timers, session_id) = (
            self.log.clone(),
            Rc::clone(&self.timers),
            session_id.to_owned(),
        );
        Box::pin(async move {
            tokio::select! {
                biased;
                () = signal.cancelled() => {
                    log.push(json!([now_of(&timers), "stopped-waiting", session_id]));
                    false
                }
                answer = answer => answer.unwrap(),
            }
        })
    }

    fn read_pending_draft(
        &self,
        session_id: &str,
    ) -> LocalBoxFuture<'static, Result<Option<String>, Caught>> {
        self.log
            .push(json!([now_of(&self.timers), "read-draft", session_id]));
        let draft = self.draft.borrow().clone();
        Box::pin(async move {
            match draft.as_deref() {
                Some("throws") => Err(Caught::named("Error", "the terminal is gone")),
                _ => Ok(draft),
            }
        })
    }

    fn on_session_changed(&self, listener: StatusListener) -> Listening {
        self.on_changed.listen(listener)
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Submission {
    Throws { throws: String },
    Result(Submitted),
}

/// A `SubmitKeystrokesResult` as the recordings have it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Submitted {
    outcome: String,
    #[serde(default)]
    unconfirmed_commands: Vec<String>,
    #[serde(default)]
    deliveries: Vec<Delivered>,
    discarded_draft: Option<String>,
    #[serde(default)]
    interrupted_turn: bool,
    held_by: Option<String>,
    #[serde(default)]
    reached_permission_prompt: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Delivered {
    text: String,
    first_sent_at: Option<Number>,
    confirmed: bool,
}

impl From<Submitted> for SubmitKeystrokesResult {
    fn from(submitted: Submitted) -> Self {
        let deliveries = submitted
            .deliveries
            .into_iter()
            .map(|delivered| CommandDelivery {
                text: delivered.text,
                first_sent_at: delivered.first_sent_at,
                confirmed: delivered.confirmed,
            });
        Self {
            outcome: match submitted.outcome.as_str() {
                "confirmed" => InjectionOutcome::Confirmed,
                "unconfirmed" => InjectionOutcome::Unconfirmed,
                "failed" => InjectionOutcome::Failed,
                "aborted" => InjectionOutcome::Aborted,
                other => panic!("no outcome {other}"),
            },
            unconfirmed_commands: submitted.unconfirmed_commands,
            deliveries: deliveries.collect(),
            discarded_draft: submitted.discarded_draft,
            interrupted_turn: submitted.interrupted_turn,
            held_by: submitted.held_by,
            reached_permission_prompt: submitted.reached_permission_prompt,
        }
    }
}

struct Typing {
    log: Log,
    timers: Rc<Timers>,
    submissions: RefCell<VecDeque<(u64, Submission)>>,
}

impl Keystrokes for Typing {
    fn submit_keystrokes(
        &self,
        session_id: &str,
        commands: Vec<InjectionCommand>,
        options: SubmitKeystrokesOptions,
    ) -> LocalBoxFuture<'static, Result<SubmitKeystrokesResult, Caught>> {
        let how = json!({
            "freshlySpawned": options.freshly_spawned,
            "pendingDraft": options.pending_draft,
            "interruptingTurn": options.interrupting_turn,
            "verifies": options.verifier.is_some(),
            "source": options.source,
        });
        self.log.push(json!([
            now_of(&self.timers),
            "type",
            session_id,
            commands.iter().map(command_json).collect::<Vec<_>>(),
            how
        ]));
        let result = |outcome| SubmitKeystrokesResult {
            outcome,
            unconfirmed_commands: Vec::new(),
            deliveries: Vec::new(),
            discarded_draft: None,
            interrupted_turn: false,
            held_by: None,
            reached_permission_prompt: false,
        };
        let next = self.submissions.borrow_mut().pop_front();
        let (delay, submission) = match next {
            Some((delay, Submission::Throws { throws })) => {
                (delay, Err(Caught::named("Error", &throws)))
            }
            Some((delay, Submission::Result(submitted))) => (delay, Ok(submitted.into())),
            None => (0, Ok(result(InjectionOutcome::Confirmed))),
        };
        let (wake, woken) = oneshot::channel();
        let stopped = options.signal.unwrap();
        if delay > 0 {
            self.timers.after(Duration::from_millis(delay), move || {
                // Nobody waits for a submission that was stopped.
                let _ = wake.send(());
            });
        }
        Box::pin(async move {
            if delay > 0 {
                tokio::select! {
                    biased;
                    () = stopped.cancelled() => return Ok(result(InjectionOutcome::Aborted)),
                    _ = woken => {}
                }
            }
            submission
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Options {
    #[serde(default)]
    freshly_spawned: bool,
    mode: Option<Value>,
    timeout_ms: Option<u64>,
    answers: Option<VecDeque<Value>>,
    escalate: Option<Value>,
}

fn scheduled(options: Options, log: &Log, timers: &Rc<Timers>) -> ScheduleKeystrokesOptions {
    let verifier = options.answers.map(|answers| -> CommandVerifier {
        let (log, timers, answers) = (log.clone(), Rc::clone(timers), RefCell::new(answers));
        Rc::new(move |text, sent_at, mode| {
            log.push(json!([
                now_of(&timers),
                "verify",
                text,
                Number::new(sent_at),
                mode
            ]));
            let mut answers = answers.borrow_mut();
            let answer = if answers.len() > 1 {
                answers.pop_front()
            } else {
                answers.front().cloned()
            };
            let answer = answer.unwrap().as_bool();
            Box::pin(async move { answer.ok_or_else(|| Caught::named("Error", "no transcript")) })
        })
    });
    let escalate = options.escalate.map(|answer| -> EscalationHandler {
        let (log, timers) = (log.clone(), Rc::clone(timers));
        Rc::new(move |texts| {
            log.push(json!([now_of(&timers), "restart", texts]));
            let answer = answer.as_bool();
            Box::pin(async move { answer.ok_or_else(|| Caught::named("Error", "no free slot")) })
        })
    });
    let (log, timers) = (log.clone(), Rc::clone(timers));
    ScheduleKeystrokesOptions {
        freshly_spawned: options.freshly_spawned,
        verifier,
        mode: options.mode.map(|mode| read(&mode)),
        timeout: options.timeout_ms.map(Duration::from_millis),
        escalate,
        on_outcome: Some(Rc::new(move |report| {
            log.push(json!([now_of(&timers), "report", report]));
        })),
    }
}

fn turn_options(options: &Value, signal: &CancellationToken) -> TurnCompletionOptions {
    let time = |name: &str| {
        options
            .get(name)
            .and_then(Value::as_u64)
            .map(Duration::from_millis)
    };
    let defaults = TurnCompletionOptions::default();
    TurnCompletionOptions {
        quiet: time("quietMs").unwrap_or(defaults.quiet),
        timeout: time("timeoutMs").unwrap_or(defaults.timeout),
        signal: signal.clone(),
        accept_held: options
            .get("acceptHeld")
            .and_then(Value::as_bool)
            .unwrap_or_default(),
        idle_without_quiet: time("idleWithoutQuietMs"),
    }
}

fn story(steps: &[Vec<Value>]) -> Vec<Value> {
    let thread = TestThread::starting_at(0);
    let (log, timers) = (Log::default(), Rc::clone(&thread.main.timers));
    let sessions = Sessions::new(&log, &timers);
    let typing = Rc::new(Typing {
        log: log.clone(),
        timers: Rc::clone(&timers),
        submissions: RefCell::default(),
    });
    let scheduler =
        TerminalSubmitScheduler::new(thread.main.clone(), sessions.clone(), typing.clone());
    let (turn, idle) = (CancellationToken::new(), CancellationToken::new());
    thread.advance(1_000);
    let run = |step: &[Value]| {
        let text = |index: usize| step[index].as_str().unwrap();
        let whole = |index: usize| step[index].as_u64().unwrap();
        match text(0) {
            "wait" => thread.advance(whole(1)),
            "emit" => sessions.emit(text(1), text(2), step.get(3).unwrap_or(&Value::Null)),
            "status" => {
                let mut statuses = sessions.status.borrow_mut();
                match read::<Option<SessionStatus>>(&step[2]) {
                    Some(status) => statuses.insert(text(1).to_owned(), status),
                    None => statuses.remove(text(1)),
                };
            }
            "launching" => {
                sessions.launching.borrow_mut().insert(text(1).to_owned());
            }
            "launched" => {
                sessions.launching.borrow_mut().remove(text(1));
                let waiting = sessions.launches.borrow_mut().remove(text(1));
                for launched in waiting.into_iter().flatten() {
                    // The scheduler may have stopped waiting.
                    let _ = launched.send(step[2].as_bool().unwrap());
                }
            }
            "held" => sessions.held.set(step[1].as_bool().unwrap()),
            "draft" => *sessions.draft.borrow_mut() = read(&step[1]),
            "submission" => typing
                .submissions
                .borrow_mut()
                .push_back((whole(1), read(&step[2]))),
            "schedule" => {
                let commands: Vec<InjectionCommand> = read(&step[2]);
                let options = scheduled(read(&step[3]), &log, &timers);
                let task_id = step.get(4).map_or(TASK, |_| text(4));
                scheduler.schedule_keystrokes(task_id, text(1), &commands, options);
            }
            "cancel" => scheduler.cancel(TASK),
            "cancelAll" => scheduler.cancel_all(),
            "pending" => log.push(json!([
                thread.now(),
                "pending",
                scheduler.has_pending(TASK)
            ])),
            "idle" => {
                let (scheduler, idle) = (Rc::clone(&scheduler), idle.clone());
                let (log, timers, timeout) = (log.clone(), Rc::clone(&timers), whole(1));
                (thread.main.spawn)(Box::pin(async move {
                    let timeout = Duration::from_millis(timeout);
                    let answer = scheduler.await_idle(TASK, timeout, &idle).await;
                    log.push(json!([now_of(&timers), "idle", answer]));
                }));
            }
            "abortIdle" => idle.cancel(),
            "turn" => {
                let options = turn_options(&step[1], &turn);
                let as_turns: Rc<dyn TurnSessions> = sessions.clone();
                let wait = wait_for_turn_completion(&thread.main, &as_turns, "session-1", options);
                let (log, timers, sessions) =
                    (log.clone(), Rc::clone(&timers), Rc::clone(&sessions));
                (thread.main.spawn)(Box::pin(async move {
                    let answer = wait.await;
                    log.push(json!([
                        now_of(&timers),
                        "turn",
                        answer,
                        sessions.listening()
                    ]));
                }));
            }
            "abortTurn" => turn.cancel(),
            other => panic!("no step {other}"),
        }
    };
    for step in steps {
        if step[0] == "atOnce" {
            step[1..]
                .iter()
                .for_each(|step| run(step.as_array().unwrap()));
        } else {
            run(step);
        }
        thread.advance(0);
    }
    log.push(json!([
        thread.now(),
        "end",
        scheduler.has_pending(TASK),
        sessions.listening()
    ]));
    log.take()
}

#[test]
fn waits_for_the_end_of_a_turn() {
    for case in cases("turn-completion") {
        case.assert_returns(&story(&case.argument::<Vec<Vec<Value>>>(0)));
    }
}

/// Somebody who asks why a command was late or never typed finds it in the log.
#[test]
fn says_in_the_log_why_a_command_waits_or_is_not_typed() {
    let written = Written::listen();
    for case in cases("terminal-submit-scheduler") {
        story(&case.argument::<Vec<Vec<Value>>>(0));
    }
    let lines = written.take();
    let scheduler = "[TerminalSubmitScheduler]";
    for line in [
        format!("INFO {scheduler} No session %"),
        format!("INFO {scheduler} Queued burst 1 for task task-123 (burst in flight)"),
        format!(
            "INFO {scheduler} Session session- for task task-123 is still starting, holding the burst"
        ),
        format!("WARN {scheduler} Task task-123: %"),
        format!("ERROR {scheduler} Burst failed for task task-123: %"),
        format!(
            "WARN {scheduler} Deferred wait timed out for task task-123, delivering immediately"
        ),
        format!(
            "INFO {scheduler} Escalated task task-123: restarted with the command as the prompt"
        ),
        format!("INFO {scheduler} Confirmed task task-123 late: %"),
        format!("INFO {scheduler} 30s fallback for task task-123 -- delivering anyway"),
        format!("WARN {scheduler} Hard timeout (%"),
        format!("INFO {scheduler} Queued session session- %"),
        format!(
            "INFO {scheduler} Session session- exited -- cancelling injection for task task-123"
        ),
    ] {
        assert_written(&lines, &line);
    }
}

#[test]
fn types_commands_when_the_agent_can_take_them() {
    for case in cases("terminal-submit-scheduler") {
        case.assert_returns(&story(&case.argument::<Vec<Vec<Value>>>(0)));
    }
}

/// A turn that is taken as over while its terminal still paints can be told from one that ended.
#[test]
fn says_in_the_log_that_a_painting_terminal_was_not_waited_for() {
    let written = Written::listen();
    for case in cases("turn-completion") {
        story(&case.argument::<Vec<Vec<Value>>>(0));
    }
    assert_written(
        &written.take(),
        "WARN [turn-completion] Session session- has been idle %",
    );
}

/// What happens first ends a wait. What it is told after that, in the same breath, changes nothing and leaves no
/// timer behind.
#[test]
fn only_the_first_end_of_a_turn_counts() {
    let thread = TestThread::starting_at(0);
    let sessions = Sessions::new(&Log::default(), &thread.main.timers);
    let as_turns: Rc<dyn TurnSessions> = sessions.clone();
    let wait_from = |state: ActivityState, quiet: Duration| {
        sessions
            .activity
            .borrow_mut()
            .insert("session-1".to_owned(), state);
        let options = TurnCompletionOptions {
            quiet,
            ..TurnCompletionOptions::default()
        };
        wait_for_turn_completion(&thread.main, &as_turns, "session-1", options)
    };

    // Who listened before the wait did ends the terminal, when it hears that the terminal drew.
    let others = Rc::clone(&sessions);
    let ends_it: Rc<dyn Fn(&str)> = Rc::new(move |id| others.emit("exit", id, &Value::Null));
    let earlier = sessions.on_output_seen.listen(ends_it);
    let wait = wait_from(ActivityState::Idle, Duration::from_millis(1_500));
    sessions.emit("output-seen", "session-1", &Value::Null);
    assert_eq!(futures_executor::block_on(wait), TurnCompletion::Exited);
    assert_eq!(thread.main.timers.next_deadline(), None);
    drop(earlier);

    // Here the turn is over first, and the end of the terminal comes too late to be the answer.
    let others = Rc::clone(&sessions);
    let turns_idle: Rc<dyn Fn(&str)> =
        Rc::new(move |id| others.emit("activity", id, &json!("idle")));
    let _earlier = sessions.on_exit.listen(turns_idle);
    let wait = wait_from(ActivityState::Thinking, Duration::ZERO);
    sessions.emit("exit", "session-1", &Value::Null);
    assert_eq!(futures_executor::block_on(wait), TurnCompletion::Completed);
}
