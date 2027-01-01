//! When a command is typed into a task's agent: at once, after its turn, or once it has started.
//!
//! Commands of one task go one after the other. One that could not be confirmed may restart the agent with the
//! command as its message, which only happens when the turn is over and the command still is not there.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::{Rc, Weak};
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_activity_tracking::TimerId;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_pty_lifecycle::terminal_submit::{
    CommandDelivery, CommandVerifier, InjectionCommand, InjectionOutcome, InjectionVerifyMode,
    SubmitKeystrokesOptions,
};
use kangentic_shared_types::{ActivityState, AutoCommandMode, SessionStatus};
use serde::Serialize;
use tokio_util::sync::CancellationToken;

use crate::main_thread::{Listening, MainThread};
use crate::messages::keystrokes::Keystrokes;
use crate::messages::turn_completion::{
    TurnCompletion, TurnCompletionOptions, TurnSessions, wait_for_turn_completion,
};
use crate::short;

pub const AGENT_NOT_STARTED_REASON: &str =
    "The agent had not started, so the message was not sent.";

const LATE_CONFIRM_POLL: Duration = Duration::from_secs(1);
const IDLE_POLL_MS: f64 = 100.0;
const DEFAULT_TIMEOUT: Duration = Duration::from_mins(2);
/// How long a new agent may say nothing before the command is typed all the same.
const READY_FALLBACK: Duration = Duration::from_secs(30);

const REPLACED: &str = "A newer command for this task replaced it before it was sent.";
const MOVED_ON: &str = "The task moved on before the command was sent.";
const NOT_CONFIRMED: &str = "The command could not be confirmed in the agent transcript.";

/// Told a session and its new status.
pub type StatusListener = Rc<dyn Fn(&str, &SessionStatus)>;

/// What the scheduler asks of the session manager.
pub trait SchedulerSessions: TurnSessions {
    /// `getSession(sessionId)?.status`
    fn status(&self, session_id: &str) -> Option<SessionStatus>;

    /// `isAgentLaunching`: the terminal runs, and the agent in it does not yet.
    fn is_agent_launching(&self, session_id: &str) -> bool;

    /// `awaitAgentLaunched`
    fn await_agent_launched(
        &self,
        session_id: &str,
        timeout: Duration,
        signal: CancellationToken,
    ) -> LocalBoxFuture<'static, bool>;

    /// `readPendingDraft`: what the user has typed and not sent.
    fn read_pending_draft(
        &self,
        session_id: &str,
    ) -> LocalBoxFuture<'static, Result<Option<String>, Caught>>;

    /// `session-changed`, until the answer is dropped.
    fn on_session_changed(&self, listener: StatusListener) -> Listening;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ReportOutcome {
    Confirmed,
    Unconfirmed,
    Failed,
    Cancelled,
}

/// What became of the commands of one call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InjectionReport {
    pub task_id: String,
    pub session_id: String,
    pub commands: Vec<String>,
    pub outcome: ReportOutcome,
    pub unconfirmed_commands: Vec<String>,
    pub discarded_draft: Option<String>,
    pub interrupted_turn: bool,
    /// The agent was restarted with the commands as its message.
    pub escalated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// `false` when it is certain that the agent got nothing.
    #[serde(skip_serializing_if = "Clone::clone")]
    pub text_reached_agent: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub reached_permission_prompt: bool,
}

/// Restarts the agent with the commands as its message. Answers whether it did.
pub type EscalationHandler =
    Rc<dyn Fn(Vec<String>) -> LocalBoxFuture<'static, Result<bool, Caught>>>;

#[derive(Clone, Default)]
pub struct ScheduleKeystrokesOptions {
    /// The agent has just been started, so it has to be ready first.
    pub freshly_spawned: bool,
    pub verifier: Option<CommandVerifier>,
    /// `None` is `Immediate`.
    pub mode: Option<AutoCommandMode>,
    pub timeout: Option<Duration>,
    pub escalate: Option<EscalationHandler>,
    pub on_outcome: Option<Rc<dyn Fn(InjectionReport)>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum IdleWait {
    Idle,
    Timeout,
    Aborted,
}

#[derive(Clone)]
struct QueuedBurst {
    session_id: String,
    commands: Vec<InjectionCommand>,
    options: ScheduleKeystrokesOptions,
}

impl QueuedBurst {
    fn texts(&self) -> Vec<String> {
        self.commands
            .iter()
            .map(|command| command.text.clone())
            .collect()
    }

    /// The report of a burst that was typed and not confirmed.
    fn report(&self, task_id: &str) -> InjectionReport {
        InjectionReport {
            task_id: task_id.to_owned(),
            session_id: self.session_id.clone(),
            commands: self.texts(),
            outcome: ReportOutcome::Failed,
            unconfirmed_commands: self.texts(),
            discarded_draft: None,
            interrupted_turn: false,
            escalated: false,
            reason: None,
            text_reached_agent: true,
            reached_permission_prompt: false,
        }
    }

    fn tell(&self, report: InjectionReport) {
        if let Some(on_outcome) = &self.options.on_outcome {
            on_outcome(report);
        }
    }

    fn tell_not_sent(&self, task_id: &str, outcome: ReportOutcome, reason: &str) {
        self.tell(InjectionReport {
            outcome,
            reason: Some(reason.to_owned()),
            text_reached_agent: false,
            ..self.report(task_id)
        });
    }
}

type Queue = Rc<RefCell<VecDeque<QueuedBurst>>>;

/// The burst that is being typed, and those that wait for it.
struct ActiveBurst {
    signal: CancellationToken,
    queue: Queue,
}

/// A burst that waits for a turn's end, or for a new agent to be ready.
struct Deferred {
    number: u64,
    burst: QueuedBurst,
    /// Ends the wait when it is dropped.
    _wait: Box<dyn Any>,
}

/// The bursts that wait for the agent to be started in its terminal.
struct LaunchWait {
    session_id: String,
    signal: CancellationToken,
    bursts: RefCell<Vec<QueuedBurst>>,
}

/// By task, in the order they came.
#[derive(Default)]
struct Waiting {
    deferred: IndexMap<String, Deferred>,
    active: IndexMap<String, Rc<ActiveBurst>>,
    launch_waits: IndexMap<String, Rc<LaunchWait>>,
}

pub struct TerminalSubmitScheduler {
    main: MainThread,
    sessions: Rc<dyn SchedulerSessions>,
    keystrokes: Rc<dyn Keystrokes>,
    waiting: RefCell<Waiting>,
    given_so_far: Cell<u64>,
    this: Weak<Self>,
}

impl TerminalSubmitScheduler {
    #[must_use]
    pub fn new(
        main: MainThread,
        sessions: Rc<dyn SchedulerSessions>,
        keystrokes: Rc<dyn Keystrokes>,
    ) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            main,
            sessions,
            keystrokes,
            waiting: RefCell::default(),
            given_so_far: Cell::new(0),
            this: Weak::clone(this),
        })
    }

    /// Types the commands as soon as `options` allows. What became of them is told to `on_outcome`.
    pub fn schedule_keystrokes(
        &self,
        task_id: &str,
        session_id: &str,
        commands: &[InjectionCommand],
        options: ScheduleKeystrokesOptions,
    ) {
        if commands.is_empty() {
            return;
        }
        let burst = QueuedBurst {
            session_id: session_id.to_owned(),
            commands: commands.to_vec(),
            options,
        };
        let Some(status) = self.sessions.status(session_id) else {
            tracing::info!(
                "[TerminalSubmitScheduler] No session {} for task {} -- skipping",
                short(session_id),
                short(task_id)
            );
            burst.tell_not_sent(
                task_id,
                ReportOutcome::Failed,
                "The session was no longer running.",
            );
            return;
        };
        let is_queued = status == SessionStatus::Queued;
        if burst.options.freshly_spawned || is_queued {
            self.cancel_for(task_id, REPLACED);
            self.schedule_when_ready(task_id, burst, is_queued);
            return;
        }
        let launch_wait = self.waiting.borrow().launch_waits.get(task_id).cloned();
        if let Some(launch_wait) = launch_wait {
            if launch_wait.session_id == session_id {
                launch_wait.bursts.borrow_mut().push(burst);
                return;
            }
            self.drop_launch_wait(task_id, REPLACED);
        }
        if self.sessions.is_agent_launching(session_id) {
            self.schedule_after_launch(task_id, burst);
        } else {
            self.schedule_ready(task_id, burst);
        }
    }

    /// The agent runs.
    fn schedule_ready(&self, task_id: &str, burst: QueuedBurst) {
        let active = self.waiting.borrow().active.get(task_id).cloned();
        if let Some(active) = active {
            active.queue.borrow_mut().push_back(burst);
            tracing::info!(
                "[TerminalSubmitScheduler] Queued burst {} for task {} (burst in flight)",
                active.queue.borrow().len(),
                short(task_id)
            );
        } else if burst.options.mode == Some(AutoCommandMode::Deferred) {
            if let Some(pending) = self.take_deferred(task_id) {
                pending
                    .burst
                    .tell_not_sent(task_id, ReportOutcome::Cancelled, REPLACED);
            }
            self.schedule_after_turn(task_id, burst);
        } else {
            self.start_burst(task_id, burst);
        }
    }

    fn schedule_after_launch(&self, task_id: &str, burst: QueuedBurst) {
        let session_id = burst.session_id.clone();
        let timeout = burst.options.timeout.unwrap_or(DEFAULT_TIMEOUT);
        let launch_wait = Rc::new(LaunchWait {
            session_id: session_id.clone(),
            signal: CancellationToken::new(),
            bursts: RefCell::new(vec![burst]),
        });
        self.waiting
            .borrow_mut()
            .launch_waits
            .insert(task_id.to_owned(), Rc::clone(&launch_wait));
        tracing::info!(
            "[TerminalSubmitScheduler] Session {} for task {} is still starting, holding the burst",
            short(&session_id),
            short(task_id)
        );
        let launched =
            self.sessions
                .await_agent_launched(&session_id, timeout, launch_wait.signal.clone());
        self.run_for(task_id, async move |this, task_id| {
            let is_launched = launched.await;
            {
                let launch_waits = &mut this.waiting.borrow_mut().launch_waits;
                let current = launch_waits.get(task_id);
                if !current.is_some_and(|current| Rc::ptr_eq(current, &launch_wait)) {
                    return;
                }
                launch_waits.shift_remove(task_id);
            }
            let held = launch_wait.bursts.take();
            if is_launched {
                for burst in held {
                    this.schedule_ready(task_id, burst);
                }
                return;
            }
            let is_running = this.sessions.status(&session_id) == Some(SessionStatus::Running);
            let reason = if is_running {
                AGENT_NOT_STARTED_REASON
            } else {
                "The session exited before the command could be sent."
            };
            tracing::warn!(
                "[TerminalSubmitScheduler] Task {}: {reason}",
                short(task_id)
            );
            for burst in held {
                burst.tell_not_sent(task_id, ReportOutcome::Failed, reason);
            }
        });
    }

    /// Drops everything that waits for the task, and stops what is being typed.
    pub fn cancel(&self, task_id: &str) {
        self.cancel_for(task_id, MOVED_ON);
    }

    /// [`cancel`](Self::cancel), with a reason of the caller's own for the reports.
    pub fn cancel_for(&self, task_id: &str, reason: &str) {
        self.drop_launch_wait(task_id, reason);
        if let Some(pending) = self.take_deferred(task_id) {
            pending
                .burst
                .tell_not_sent(task_id, ReportOutcome::Cancelled, reason);
        }
        let active = self.waiting.borrow().active.get(task_id).cloned();
        if let Some(active) = active {
            let dropped = active.queue.take();
            active.signal.cancel();
            for burst in dropped {
                burst.tell_not_sent(task_id, ReportOutcome::Cancelled, reason);
            }
        }
    }

    fn drop_launch_wait(&self, task_id: &str, reason: &str) {
        let launch_wait = self.waiting.borrow_mut().launch_waits.shift_remove(task_id);
        if let Some(launch_wait) = launch_wait {
            launch_wait.signal.cancel();
            for burst in launch_wait.bursts.take() {
                burst.tell_not_sent(task_id, ReportOutcome::Cancelled, reason);
            }
        }
    }

    /// Ends the wait of a deferred burst.
    fn take_deferred(&self, task_id: &str) -> Option<Deferred> {
        self.waiting.borrow_mut().deferred.shift_remove(task_id)
    }

    #[must_use]
    pub fn has_pending(&self, task_id: &str) -> bool {
        let waiting = self.waiting.borrow();
        waiting.deferred.contains_key(task_id)
            || waiting.active.contains_key(task_id)
            || waiting.launch_waits.contains_key(task_id)
    }

    /// Waits until nothing is typed or waits for the task.
    pub async fn await_idle(
        &self,
        task_id: &str,
        timeout: Duration,
        signal: &CancellationToken,
    ) -> IdleWait {
        let deadline = self.main.timers.now_ms() + timeout.as_secs_f64() * 1000.0;
        loop {
            if signal.is_cancelled() {
                return IdleWait::Aborted;
            }
            if !self.has_pending(task_id) {
                return IdleWait::Idle;
            }
            let remaining = deadline - self.main.timers.now_ms();
            if remaining <= 0.0 {
                return IdleWait::Timeout;
            }
            let pause = Duration::from_secs_f64(remaining.min(IDLE_POLL_MS) / 1000.0);
            tokio::select! {
                biased;
                () = signal.cancelled() => {}
                () = self.main.sleep(pause) => {}
            }
        }
    }

    /// The app ends. What waits is dropped, and nobody is told. What is being typed stops, and is still reported.
    pub fn cancel_all(&self) {
        let (launch_waits, deferred, active) = {
            let mut waiting = self.waiting.borrow_mut();
            let active: Vec<_> = waiting.active.values().cloned().collect();
            let launch_waits = std::mem::take(&mut waiting.launch_waits);
            (launch_waits, std::mem::take(&mut waiting.deferred), active)
        };
        for launch_wait in launch_waits.values() {
            launch_wait.bursts.borrow_mut().clear();
            launch_wait.signal.cancel();
        }
        drop(deferred);
        for burst in active {
            burst.queue.borrow_mut().clear();
            burst.signal.cancel();
        }
    }

    /// Runs `work` for the task, unless the scheduler is gone by then.
    fn run_for(&self, task_id: &str, work: impl AsyncFnOnce(&Self, &str) + 'static) {
        let (this, task_id) = (Weak::clone(&self.this), task_id.to_owned());
        self.main.run(async move {
            if let Some(this) = this.upgrade() {
                work(&this, &task_id).await;
            }
        });
    }

    fn start_burst(&self, task_id: &str, burst: QueuedBurst) {
        self.run_burst(task_id, burst, Queue::default());
    }

    fn run_burst(&self, task_id: &str, burst: QueuedBurst, queue: Queue) {
        let entry = Rc::new(ActiveBurst {
            signal: CancellationToken::new(),
            queue,
        });
        self.waiting
            .borrow_mut()
            .active
            .insert(task_id.to_owned(), Rc::clone(&entry));
        let draft = self.sessions.read_pending_draft(&burst.session_id);
        self.run_for(task_id, async move |this, task_id| {
            let report = this.deliver(task_id, &burst, &entry, draft).await;
            burst.tell(report);
            let next = {
                let mut waiting = this.waiting.borrow_mut();
                let current = waiting.active.get(task_id);
                if !current.is_some_and(|current| Rc::ptr_eq(current, &entry)) {
                    return;
                }
                let next = entry.queue.borrow_mut().pop_front();
                if next.is_none() {
                    waiting.active.shift_remove(task_id);
                }
                next
            };
            if let Some(next) = next {
                this.run_burst(task_id, next, Rc::clone(&entry.queue));
            }
        });
    }

    async fn deliver(
        &self,
        task_id: &str,
        burst: &QueuedBurst,
        entry: &ActiveBurst,
        draft: LocalBoxFuture<'static, Result<Option<String>, Caught>>,
    ) -> InjectionReport {
        let report = burst.report(task_id);
        let typed = async {
            let pending_draft = draft.await?;
            let activity = self.sessions.activity(&burst.session_id);
            let options = SubmitKeystrokesOptions {
                freshly_spawned: burst.options.freshly_spawned,
                pending_draft,
                interrupting_turn: activity == Some(ActivityState::Thinking),
                verifier: burst.options.verifier.clone(),
                signal: Some(entry.signal.clone()),
                source: Some(format!("task:{}", short(task_id))),
                ..SubmitKeystrokesOptions::default()
            };
            self.keystrokes
                .submit_keystrokes(&burst.session_id, burst.commands.clone(), options)
                .await
        };
        let result = match typed.await {
            Ok(result) => result,
            Err(error) => {
                let message = error.to_string();
                // Any failure that speaks of an abort counts as one, as in the original.
                if message.contains("abort") {
                    return InjectionReport {
                        outcome: ReportOutcome::Cancelled,
                        ..report
                    };
                }
                tracing::error!(
                    "[TerminalSubmitScheduler] Burst failed for task {}: {message}",
                    short(task_id)
                );
                return InjectionReport {
                    reason: Some(message),
                    ..report
                };
            }
        };
        let typed_nothing = result.deliveries.is_empty();
        let report = InjectionReport {
            outcome: match result.outcome {
                InjectionOutcome::Confirmed => ReportOutcome::Confirmed,
                InjectionOutcome::Unconfirmed => ReportOutcome::Unconfirmed,
                InjectionOutcome::Failed => ReportOutcome::Failed,
                InjectionOutcome::Aborted => ReportOutcome::Cancelled,
            },
            unconfirmed_commands: result.unconfirmed_commands,
            discarded_draft: result.discarded_draft,
            interrupted_turn: result.interrupted_turn,
            text_reached_agent: !(result.outcome == InjectionOutcome::Aborted && typed_nothing),
            ..report
        };
        if let Some(held_by) = result.held_by.filter(|reason| !reason.is_empty()) {
            return InjectionReport {
                reason: Some(format!("Not sent: {held_by}.")),
                text_reached_agent: report.text_reached_agent && !typed_nothing,
                ..report
            };
        }
        if result.reached_permission_prompt {
            return InjectionReport {
                outcome: ReportOutcome::Failed,
                reason: Some(
                    "An Enter reached a permission prompt, so it may have answered it.".to_owned(),
                ),
                reached_permission_prompt: true,
                ..report
            };
        }
        if result.outcome == InjectionOutcome::Failed {
            return self
                .escalate(task_id, burst, entry, report, &result.deliveries)
                .await;
        }
        report
    }

    fn schedule_after_turn(&self, task_id: &str, burst: QueuedBurst) {
        let signal = CancellationToken::new();
        let number = self.defer(task_id, &burst, Box::new(signal.clone().drop_guard()));
        let defaults = TurnCompletionOptions::default();
        let options = TurnCompletionOptions {
            timeout: burst.options.timeout.unwrap_or(defaults.timeout),
            signal,
            ..defaults
        };
        let turn = self.wait_for_turn(&burst.session_id, options);
        self.run_for(task_id, async move |this, task_id| {
            let completion = turn.await;
            if !this.is_deferred(task_id, number) {
                return;
            }
            this.take_deferred(task_id);
            match completion {
                TurnCompletion::Aborted => return,
                TurnCompletion::Exited => {
                    let reason = "The session exited before its turn finished, so the command was not sent.";
                    burst.tell_not_sent(task_id, ReportOutcome::Failed, reason);
                    return;
                }
                TurnCompletion::Timeout => tracing::warn!(
                    "[TerminalSubmitScheduler] Deferred wait timed out for task {}, delivering immediately",
                    short(task_id)
                ),
                TurnCompletion::Completed => {}
            }
            this.start_burst(task_id, burst);
        });
    }

    fn wait_for_turn(
        &self,
        session_id: &str,
        options: TurnCompletionOptions,
    ) -> LocalBoxFuture<'static, TurnCompletion> {
        let sessions: Rc<dyn TurnSessions> = Rc::<dyn SchedulerSessions>::clone(&self.sessions);
        wait_for_turn_completion(&self.main, &sessions, session_id, options)
    }

    fn defer(&self, task_id: &str, burst: &QueuedBurst, wait: Box<dyn Any>) -> u64 {
        let number = self.given_so_far.get() + 1;
        self.given_so_far.set(number);
        let deferred = Deferred {
            number,
            burst: burst.clone(),
            _wait: wait,
        };
        let replaced = self
            .waiting
            .borrow_mut()
            .deferred
            .insert(task_id.to_owned(), deferred);
        drop(replaced);
        number
    }

    fn is_deferred(&self, task_id: &str, number: u64) -> bool {
        let waiting = self.waiting.borrow();
        let current = waiting.deferred.get(task_id);
        current.is_some_and(|current| current.number == number)
    }

    /// Commands were typed and not confirmed. Restarts the agent with them once its turn is over, unless they
    /// turn up in its conversation before.
    async fn escalate(
        &self,
        task_id: &str,
        burst: &QueuedBurst,
        entry: &ActiveBurst,
        report: InjectionReport,
        deliveries: &[CommandDelivery],
    ) -> InjectionReport {
        let because = |reason: String| InjectionReport {
            reason: Some(reason),
            ..report.clone()
        };
        let mut unconfirmed = report.unconfirmed_commands.clone();
        let mut escalatable = Vec::new();
        for command in &burst.commands {
            if command.verify != InjectionVerifyMode::Submitted
                || command.escalatable == Some(false)
            {
                continue;
            }
            if let Some(index) = unconfirmed.iter().position(|text| *text == command.text) {
                unconfirmed.remove(index);
                escalatable.push(command.text.clone());
            }
        }
        let Some(restart) = burst
            .options
            .escalate
            .as_ref()
            .filter(|_| !escalatable.is_empty())
        else {
            return because(NOT_CONFIRMED.to_owned());
        };

        let late_checks: Vec<LateCheck> = deliveries
            .iter()
            .filter(|delivery| !delivery.confirmed && escalatable.contains(&delivery.text))
            .filter_map(|delivery| {
                Some(LateCheck {
                    text: delivery.text.clone(),
                    first_sent_at: delivery.first_sent_at?.get(),
                })
            })
            .collect();
        let verifier = burst.options.verifier.as_ref();
        let verifier = verifier.filter(|_| late_checks.len() == escalatable.len());
        let turn = self.wait_for_turn(
            &burst.session_id,
            TurnCompletionOptions {
                signal: entry.signal.clone(),
                ..TurnCompletionOptions::default()
            },
        );
        let completion = tokio::select! {
            biased;
            completion = turn => Some(completion),
            () = self.until_confirmed_late(verifier, &late_checks) => None,
        };
        match completion {
            None => return self.confirmed_late(task_id, report, &late_checks),
            Some(TurnCompletion::Completed) => {}
            Some(other) => {
                return because(format!(
                    "The command could not be confirmed, and the session was not safe to restart ({}).",
                    other.as_str()
                ));
            }
        }
        if is_confirmed_late(verifier, &late_checks).await {
            return self.confirmed_late(task_id, report, &late_checks);
        }
        match restart(escalatable).await {
            Ok(true) => {
                tracing::info!(
                    "[TerminalSubmitScheduler] Escalated task {}: restarted with the command as the prompt",
                    short(task_id)
                );
                InjectionReport {
                    escalated: true,
                    unconfirmed_commands: Vec::new(),
                    ..report
                }
            }
            Ok(false) => because(
                "The command could not be confirmed, and the session restart did not run."
                    .to_owned(),
            ),
            Err(error) => because(format!(
                "The command could not be confirmed, and the retry failed: {error}"
            )),
        }
    }

    async fn until_confirmed_late(&self, verifier: Option<&CommandVerifier>, checks: &[LateCheck]) {
        if verifier.is_none() {
            return std::future::pending().await;
        }
        while !is_confirmed_late(verifier, checks).await {
            self.main.sleep(LATE_CONFIRM_POLL).await;
        }
    }

    fn confirmed_late(
        &self,
        task_id: &str,
        report: InjectionReport,
        confirmed: &[LateCheck],
    ) -> InjectionReport {
        for check in confirmed {
            tracing::info!(
                "[TerminalSubmitScheduler] Confirmed task {} late: \"{}\" landed {}ms after the first Enter; no restart",
                short(task_id),
                check.text,
                self.main.timers.now_ms() - check.first_sent_at
            );
        }
        let is_confirmed = |text: &String| confirmed.iter().any(|check| check.text == *text);
        let mut unconfirmed_commands = report.unconfirmed_commands.clone();
        unconfirmed_commands.retain(|text| !is_confirmed(text));
        if unconfirmed_commands.is_empty() {
            return InjectionReport {
                outcome: ReportOutcome::Confirmed,
                unconfirmed_commands,
                escalated: false,
                ..report
            };
        }
        InjectionReport {
            unconfirmed_commands,
            reason: Some(NOT_CONFIRMED.to_owned()),
            ..report
        }
    }

    /// Waits until a new agent shows that it takes input. `is_queued` says that its terminal has not even
    /// started.
    fn schedule_when_ready(&self, task_id: &str, burst: QueuedBurst, is_queued: bool) {
        let wait = Rc::new(ReadyWait {
            scheduler: Weak::clone(&self.this),
            main: self.main.clone(),
            task_id: task_id.to_owned(),
            burst,
            number: Cell::new(0),
            was_queued: is_queued,
            is_queued: Cell::new(is_queued),
            fallback_timer: Cell::new(None),
            hard_timer: Cell::new(None),
        });
        let listening = wait.listen(&*self.sessions);
        if !is_queued {
            wait.wait_for_cli();
        }
        let guard = ReadyGuard {
            wait: Rc::clone(&wait),
            _listening: listening,
        };
        wait.number
            .set(self.defer(task_id, &wait.burst, Box::new(guard)));
    }
}

/// A command to look for again, and when its first Enter was pressed.
struct LateCheck {
    text: String,
    first_sent_at: f64,
}

async fn is_confirmed_late(verifier: Option<&CommandVerifier>, checks: &[LateCheck]) -> bool {
    let Some(verifier) = verifier else {
        return false;
    };
    for check in checks {
        match verifier(
            &check.text,
            check.first_sent_at,
            InjectionVerifyMode::Submitted,
        )
        .await
        {
            Ok(true) => {}
            Ok(false) => return false,
            Err(error) => {
                tracing::error!("[TerminalSubmitScheduler] late confirmation check threw: {error}");
                return false;
            }
        }
    }
    true
}

/// A burst for an agent that has just been started.
struct ReadyWait {
    scheduler: Weak<TerminalSubmitScheduler>,
    main: MainThread,
    task_id: String,
    burst: QueuedBurst,
    number: Cell<u64>,
    was_queued: bool,
    is_queued: Cell<bool>,
    fallback_timer: Cell<Option<TimerId>>,
    hard_timer: Cell<Option<TimerId>>,
}

struct ReadyGuard {
    wait: Rc<ReadyWait>,
    _listening: [Listening; 3],
}

impl Drop for ReadyGuard {
    fn drop(&mut self) {
        let timers = [&self.wait.fallback_timer, &self.wait.hard_timer];
        for timer in timers.into_iter().filter_map(Cell::take) {
            self.wait.main.timers.clear(timer);
        }
    }
}

impl ReadyWait {
    /// The scheduler, while this burst is still the one that waits for the task.
    fn current(&self) -> Option<Rc<TerminalSubmitScheduler>> {
        let scheduler = self.scheduler.upgrade()?;
        scheduler
            .is_deferred(&self.task_id, self.number.get())
            .then_some(scheduler)
    }

    fn wait_for_cli(self: &Rc<Self>) {
        let timers = &self.main.timers;
        let this = Rc::clone(self);
        self.fallback_timer
            .set(Some(timers.after(READY_FALLBACK, move || {
                if let Some(scheduler) = this.current() {
                    tracing::info!(
                        "[TerminalSubmitScheduler] 30s fallback for task {} -- delivering anyway",
                        short(&this.task_id)
                    );
                    this.deliver(&scheduler);
                }
            })));
        let timeout = self.burst.options.timeout.unwrap_or(DEFAULT_TIMEOUT);
        let this = Rc::clone(self);
        self.hard_timer.set(Some(timers.after(timeout, move || {
            if let Some(scheduler) = this.current() {
                tracing::warn!(
                    "[TerminalSubmitScheduler] Hard timeout ({}ms) for task {} -- cancelling",
                    timeout.as_millis(),
                    short(&this.task_id)
                );
                this.fail(
                    &scheduler,
                    "The agent never became ready, so the command was not sent.",
                );
            }
        })));
    }

    fn deliver(&self, scheduler: &TerminalSubmitScheduler) {
        scheduler.take_deferred(&self.task_id);
        scheduler.start_burst(&self.task_id, self.burst.clone());
    }

    fn fail(&self, scheduler: &TerminalSubmitScheduler, reason: &str) {
        scheduler.take_deferred(&self.task_id);
        scheduler.cancel(&self.task_id);
        self.burst
            .tell_not_sent(&self.task_id, ReportOutcome::Failed, reason);
    }

    fn listen(self: &Rc<Self>, sessions: &dyn SchedulerSessions) -> [Listening; 3] {
        let this = Rc::clone(self);
        let on_activity = sessions.on_activity(Rc::new(move |of_session, state| {
            if of_session != this.burst.session_id || this.is_queued.get() {
                return;
            }
            // A session that was queued draws its first screen as a thinking one.
            let is_ready = state == ActivityState::Idle
                || (!this.was_queued && state == ActivityState::Thinking);
            if is_ready && let Some(scheduler) = this.current() {
                this.deliver(&scheduler);
            }
        }));
        let this = Rc::clone(self);
        let on_changed = sessions.on_session_changed(Rc::new(move |of_session, status| {
            if of_session != this.burst.session_id || !this.is_queued.get() {
                return;
            }
            let Some(scheduler) = this.current() else {
                return;
            };
            match status {
                SessionStatus::Running => {
                    this.is_queued.set(false);
                    this.wait_for_cli();
                }
                SessionStatus::Suspended | SessionStatus::Exited => {
                    tracing::info!(
                        "[TerminalSubmitScheduler] Queued session {} {} before it ran -- cancelling injection for task {}",
                        short(of_session),
                        status.as_str(),
                        short(&this.task_id)
                    );
                    this.fail(
                        &scheduler,
                        "The session stopped before it started, so the command was not sent.",
                    );
                }
                _ => {}
            }
        }));
        let this = Rc::clone(self);
        let on_exit = sessions.on_exit(Rc::new(move |of_session| {
            if of_session != this.burst.session_id {
                return;
            }
            if let Some(scheduler) = this.current() {
                tracing::info!(
                    "[TerminalSubmitScheduler] Session {} exited -- cancelling injection for task {}",
                    short(of_session),
                    short(&this.task_id)
                );
                this.fail(&scheduler, "The session exited before the command could be sent.");
            }
        }));
        [on_activity, on_changed, on_exit]
    }
}
