//! `turn-end/agent-message-delivery.ts`: sends a message to an agent that runs, and waits for the right moment.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::pin::pin;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared, select};
use kangentic_activity_tracking::Timers;
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_shared_domain::js;
use kangentic_shared_types::{AutoCommandMode, SessionStatus};
use kangentic_workflows::agent::agent_app::Background;
use tokio::sync::oneshot;

use super::{TurnEndPasses, short};
use crate::app::{Failure, InjectionOutcome, InjectionReport, PasteErrors};
use crate::runner::abort::{AbortController, AbortSignal};
use crate::turn_end::turn_app::{
    AgentMessage, AgentSessions, KeyScheduler, KeysIdle, MessageRules, OnReport, PasteOptions,
    TerminalPaste, TurnCompletion, TurnWait, TurnWaits,
};

const PASTE_THRESHOLD_CHARS: usize = 1_000;
const PASTE_TURN_WAIT_MS: f64 = 10.0 * 60_000.0;
const BACKGROUND_TURN_WAIT_MS: f64 = 60.0 * 60_000.0;
const SESSION_GONE_REASON: &str = "The session was no longer running.";
const SUPERSEDED_REASON: &str = "The task left the column before the message was sent.";
/// `AGENT_NOT_STARTED_REASON` of `terminal-submit-scheduler.ts`.
const AGENT_NOT_STARTED_REASON: &str = "The agent had not started, so the message was not sent.";
const OPENING_SETTLE_WAIT_MS: f64 = 15_000.0;
const OPENING_QUIET_MS: f64 = 500.0;
/// How long a first prompt waits for the agent's input box.
pub const OPENING_INPUT_WAIT_MS: f64 = 20_000.0;
/// The same, for an agent that shows a screen of its own first.
pub const OPENING_BOOT_SCREEN_WAIT_MS: f64 = 60.0 * 60_000.0;
const OPENING_ABORT_REASON: &str = "The task moved on before its opening prompt was sent.";

/// `needsPaste`: whether the message is too long to type, or has more than one line.
#[must_use]
pub fn needs_paste(message: &str) -> bool {
    message.contains('\n') || js::length(message) > PASTE_THRESHOLD_CHARS
}

/// A message that the caller waits for.
#[derive(Clone)]
pub struct WaitedMessage {
    pub message: AgentMessage,
    pub signal: AbortSignal,
    /// `turnWait: 'always'`. Otherwise only a `deferred` message waits for the end of the turn.
    pub always_waits_for_turn: bool,
    /// What the refusal says when the signal stops it.
    pub abort_reason: &'static str,
    pub accept_held: bool,
    pub idle_without_quiet_ms: Option<f64>,
}

/// A message that nobody waits for.
pub struct BackgroundMessage {
    pub message: AgentMessage,
    pub on_outcome: OnReport,
}

/// Someone who waits for a queued session to start. The first answer counts.
#[derive(Clone)]
struct QueuedWait(Rc<RefCell<Option<oneshot::Sender<bool>>>>);

impl QueuedWait {
    fn is_waited_for(&self) -> bool {
        self.0
            .borrow()
            .as_ref()
            .is_some_and(|wait| !wait.is_closed())
    }

    fn settle(&self, has_started: bool) {
        if let Some(wait) = self.0.borrow_mut().take() {
            // Nobody has to wait any more.
            let _ = wait.send(has_started);
        }
    }
}

/// Who a paste in the background is for, in the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteSource {
    Automation,
    HeldMessage,
}

/// A paste that nobody waits for.
pub struct BackgroundPaste {
    pub task_id: String,
    pub session_id: String,
    pub message: String,
    pub on_outcome: OnReport,
    pub accept_held: bool,
    /// The agent takes it while it works, so it does not wait for the end of the turn.
    pub into_running_turn: bool,
    pub source: PasteSource,
    /// Runs when Enter was pressed.
    pub on_entered: Option<Box<dyn FnOnce()>>,
}

/// The first prompt of an agent, typed once its terminal is ready.
#[derive(Clone)]
pub struct OpeningPrompt {
    /// `mode` and `freshly_spawned` are not looked at.
    pub message: AgentMessage,
    pub signal: AbortSignal,
    /// It has one try, and no doubt is allowed.
    pub is_single_submit: bool,
}

/// Why a first prompt was not sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpeningFailure {
    /// The task moved on. Otherwise it failed.
    pub is_cancelled: bool,
    pub reason: String,
}

/// The parts of the app that messages go through.
#[derive(Clone)]
pub struct MessageParts {
    pub sessions: Rc<dyn AgentSessions>,
    pub turns: Rc<dyn TurnWaits>,
    pub keys: Rc<dyn KeyScheduler>,
    pub terminal: Rc<dyn TerminalPaste>,
    pub paste_errors: Rc<dyn PasteErrors>,
    pub rules: Rc<dyn MessageRules>,
    pub passes: Rc<TurnEndPasses>,
    pub timers: Rc<Timers>,
    pub background: Rc<dyn Background>,
}

/// Ready once all earlier pastes of a task are over.
type Tail = Shared<LocalBoxFuture<'static, ()>>;

/// Sends messages to agents. Pastes for one task go one after the other.
pub struct AgentMessages {
    pub(crate) parts: MessageParts,
    orders: RefCell<HashMap<String, (u64, Tail)>>,
    next_order: Cell<u64>,
    queued: RefCell<Vec<(String, QueuedWait)>>,
}

/// How a paste in the background ended, and why.
type PasteEnd = (InjectionOutcome, Option<String>);

fn failed(reason: &str) -> PasteEnd {
    (InjectionOutcome::Failed, Some(reason.to_owned()))
}

fn superseded() -> PasteEnd {
    (
        InjectionOutcome::Cancelled,
        Some(SUPERSEDED_REASON.to_owned()),
    )
}

fn refusal(reason: &str) -> Failure {
    RefusalError::new(reason).into()
}

const fn turn_wait_failure(completion: TurnCompletion, abort_reason: &str) -> &str {
    match completion {
        TurnCompletion::Exited => "The agent exited before the message could be delivered.",
        TurnCompletion::Timeout => "The agent's turn did not end in time to deliver the message.",
        TurnCompletion::Aborted | TurnCompletion::Completed => abort_reason,
    }
}

impl AgentMessages {
    #[must_use]
    pub fn new(parts: MessageParts) -> Rc<Self> {
        Rc::new(Self {
            parts,
            orders: RefCell::default(),
            next_order: Cell::default(),
            queued: RefCell::default(),
        })
    }

    /// `shouldPaste`: a slash command is always typed.
    #[must_use]
    pub fn should_paste(&self, message: &str) -> bool {
        needs_paste(message) && !self.parts.rules.is_slash_command(message)
    }

    fn is_live(&self, session_id: &str) -> bool {
        let session = self.parts.sessions.get(session_id);
        session.is_some_and(|session| {
            matches!(
                session.status,
                SessionStatus::Running | SessionStatus::Queued
            )
        })
    }

    fn launch_wait_failure<'a>(
        &self,
        session_id: &str,
        signal: &AbortSignal,
        abort_reason: &'a str,
    ) -> &'a str {
        if signal.is_aborted() {
            abort_reason
        } else if self.is_live(session_id) {
            AGENT_NOT_STARTED_REASON
        } else {
            SESSION_GONE_REASON
        }
    }

    /// `runInPasteOrder`: does the work after the earlier pastes of the task. It takes its place at the call. A
    /// signal ends the wait, and not the place.
    fn in_order<Paste: Future>(
        self: &Rc<Self>,
        task_id: &str,
        signal: Option<AbortSignal>,
        paste: Paste,
    ) -> impl Future<Output = Paste::Output> + use<Paste> {
        let (paste_guard, paste_over) = oneshot::channel::<()>();
        let (tail_guard, tail_over) = oneshot::channel::<()>();
        // A place counts as free once its guard is gone.
        let tail = tail_over.map(drop).boxed_local().shared();
        let order = self.next_order.get();
        self.next_order.set(order + 1);
        let previous = self
            .orders
            .borrow_mut()
            .insert(task_id.to_owned(), (order, tail))
            .map(|(_, tail)| tail);
        let (messages, task_id, earlier) = (self.clone(), task_id.to_owned(), previous.clone());
        self.parts.background.spawn(Box::pin(async move {
            if let Some(earlier) = earlier {
                earlier.await;
            }
            // It ends when the guard is dropped.
            let _ = paste_over.await;
            drop(tail_guard);
            let mut orders = messages.orders.borrow_mut();
            if orders
                .get(&task_id)
                .is_some_and(|(current, _)| *current == order)
            {
                orders.remove(&task_id);
            }
        }));
        async move {
            let _guard = paste_guard;
            match (previous, signal) {
                (Some(previous), Some(signal)) if !signal.is_aborted() => {
                    select(previous, pin!(signal.aborted())).await;
                }
                (Some(previous), None) => previous.await,
                _ => {}
            }
            paste.await
        }
    }

    /// `deliverAgentMessageAndWait`
    ///
    /// # Errors
    /// Why it was not delivered.
    pub async fn deliver_and_wait(self: &Rc<Self>, waited: WaitedMessage) -> Result<(), Failure> {
        if !self.should_paste(&waited.message.message) {
            let signal = waited.signal;
            let delivery = self
                .parts
                .keys
                .deliver(waited.message, &signal, waited.abort_reason);
            return delivery.await;
        }
        let (messages, task_id) = (self.clone(), waited.message.task_id.clone());
        let signal = waited.signal.clone();
        self.in_order(&task_id, Some(signal), async move {
            messages.paste_and_wait(waited).await
        })
        .await
    }

    async fn paste_and_wait(&self, waited: WaitedMessage) -> Result<(), Failure> {
        let MessageParts {
            sessions,
            keys,
            timers,
            ..
        } = &self.parts;
        let WaitedMessage {
            message,
            signal,
            abort_reason,
            ..
        } = waited;
        let session_id = &message.session_id;
        if signal.is_aborted() {
            return Err(refusal(abort_reason));
        }
        if !self.is_live(session_id) {
            return Err(refusal(SESSION_GONE_REASON));
        }
        if !sessions
            .agent_launched(session_id, PASTE_TURN_WAIT_MS, &signal)
            .await
        {
            return Err(refusal(self.launch_wait_failure(
                session_id,
                &signal,
                abort_reason,
            )));
        }
        if waited.always_waits_for_turn || message.mode == AutoCommandMode::Deferred {
            let deadline = timers.now_ms() + PASTE_TURN_WAIT_MS;
            loop {
                let wait = TurnWait {
                    signal: signal.clone(),
                    timeout_ms: Some((deadline - timers.now_ms()).max(0.0)),
                    quiet_ms: None,
                    accept_held: waited.accept_held,
                    idle_without_quiet_ms: waited.idle_without_quiet_ms,
                };
                let completion = self.parts.turns.completion(session_id, wait).await;
                if completion != TurnCompletion::Completed {
                    return Err(refusal(turn_wait_failure(completion, abort_reason)));
                }
                if !keys.has_pending(&message.task_id) {
                    break;
                }
            }
        }
        if signal.is_aborted() {
            return Err(refusal(abort_reason));
        }
        let options = PasteOptions {
            source: "automation".to_owned(),
            signal: Some(signal.clone()),
            automated: true,
            ..PasteOptions::default()
        };
        let paste = self
            .parts
            .terminal
            .submit(session_id, &message.message, options);
        paste.await.map_err(|error| {
            if signal.is_aborted() {
                RefusalError::with_cause(abort_reason, error.to_string()).into()
            } else {
                error
            }
        })
    }

    /// `deliverAgentMessageInBackground`
    pub fn deliver_in_background(self: &Rc<Self>, background: BackgroundMessage) {
        let BackgroundMessage {
            message,
            on_outcome,
        } = background;
        if !self.should_paste(&message.message) {
            self.parts.keys.schedule(message, on_outcome);
            return;
        }
        let into_running_turn =
            self.pastes_mid_turn(&message.session_id, message.mode, message.freshly_spawned);
        self.paste_in_background(BackgroundPaste {
            task_id: message.task_id,
            session_id: message.session_id,
            message: message.message,
            on_outcome,
            accept_held: false,
            into_running_turn,
            source: PasteSource::Automation,
            on_entered: None,
        });
    }

    /// `pasteMidTurn`: whether the message goes in while the agent works.
    #[must_use]
    pub fn pastes_mid_turn(
        &self,
        session_id: &str,
        mode: AutoCommandMode,
        freshly_spawned: bool,
    ) -> bool {
        !freshly_spawned
            && mode == AutoCommandMode::Immediate
            && self.parts.sessions.queues_paste_mid_turn(session_id)
    }

    /// `pasteAgentMessageInBackground`: the end of the turn first, then the paste. A move of the task stops it.
    pub fn paste_in_background(self: &Rc<Self>, paste: BackgroundPaste) {
        let controller = AbortController::new();
        let tracked = self
            .parts
            .passes
            .track_delivery(&paste.task_id, &controller);
        let (messages, task_id) = (self.clone(), paste.task_id.clone());
        let work = self.in_order(&task_id, None, async move {
            messages
                .run_background_paste(paste, controller.signal())
                .await;
        });
        self.parts.background.spawn(Box::pin(async move {
            work.await;
            drop(tracked);
        }));
    }

    async fn run_background_paste(&self, mut paste: BackgroundPaste, signal: &AbortSignal) {
        let is_started = Cell::new(false);
        let on_entered = paste.on_entered.take();
        let (outcome, reason) = match self
            .try_background_paste(&paste, signal, on_entered, &is_started)
            .await
        {
            Ok(end) => end,
            Err(error) => {
                if self.parts.paste_errors.wrote_nothing(&*error) {
                    is_started.set(false);
                }
                if signal.is_aborted() {
                    superseded()
                } else {
                    let task = short(&paste.task_id);
                    tracing::error!("[agent-message] Paste failed for task {task}: {error}");
                    let detail = self.parts.paste_errors.user_facing_detail(&*error);
                    let detail = detail
                        .unwrap_or_else(|| format!("The message could not be pasted: {error}"));
                    (InjectionOutcome::Failed, Some(detail))
                }
            }
        };
        (paste.on_outcome)(&InjectionReport {
            session_id: paste.session_id,
            outcome,
            reason,
            may_have_reached_agent: is_started.get(),
        });
    }

    async fn try_background_paste(
        &self,
        paste: &BackgroundPaste,
        signal: &AbortSignal,
        on_entered: Option<Box<dyn FnOnce()>>,
        is_started: &Cell<bool>,
    ) -> Result<PasteEnd, Failure> {
        let MessageParts {
            sessions,
            turns,
            keys,
            timers,
            ..
        } = &self.parts;
        let (task_id, session_id) = (&paste.task_id, &paste.session_id);
        if signal.is_aborted() {
            return Ok(superseded());
        }
        if !self.is_live(session_id) {
            return Ok(failed(SESSION_GONE_REASON));
        }
        let deadline = timers.now_ms() + BACKGROUND_TURN_WAIT_MS;
        let time_left = || (deadline - timers.now_ms()).max(0.0);
        if !sessions
            .agent_launched(session_id, BACKGROUND_TURN_WAIT_MS, signal)
            .await
        {
            if signal.is_aborted() {
                return Ok(superseded());
            }
            return Ok(failed(self.launch_wait_failure(
                session_id,
                signal,
                SUPERSEDED_REASON,
            )));
        }
        if !sessions
            .input_ready(session_id, BACKGROUND_TURN_WAIT_MS, signal)
            .await
        {
            return Ok(if signal.is_aborted() {
                superseded()
            } else if self.is_live(session_id) {
                failed("The agent did not reach its input box in time to deliver the message.")
            } else {
                failed(SESSION_GONE_REASON)
            });
        }
        let goes_mid_turn = paste.into_running_turn
            && loop {
                match keys.idle(task_id, time_left(), signal).await {
                    KeysIdle::Aborted => return Ok(superseded()),
                    KeysIdle::Timeout => {
                        return Ok(failed(
                            "Earlier keys for the task were still being typed, so the message was not delivered.",
                        ));
                    }
                    KeysIdle::Idle => {}
                }
                if !self.is_live(session_id) {
                    return Ok(failed(SESSION_GONE_REASON));
                }
                let draft = sessions.read_pending_draft(session_id).await?;
                if signal.is_aborted() {
                    return Ok(superseded());
                }
                if draft.is_some_and(|draft| !draft.is_empty()) {
                    break false;
                }
                if !keys.has_pending(task_id) {
                    break true;
                }
            };
        if !goes_mid_turn {
            loop {
                let wait = TurnWait {
                    signal: signal.clone(),
                    timeout_ms: Some(time_left()),
                    quiet_ms: None,
                    accept_held: paste.accept_held,
                    idle_without_quiet_ms: Some(turns.paint_give_up_ms()),
                };
                match turns.completion(session_id, wait).await {
                    TurnCompletion::Completed => {}
                    TurnCompletion::Aborted => return Ok(superseded()),
                    completion => {
                        return Ok(failed(turn_wait_failure(completion, SUPERSEDED_REASON)));
                    }
                }
                if !keys.has_pending(task_id) {
                    break;
                }
            }
        }
        is_started.set(true);
        let source = match paste.source {
            PasteSource::Automation => "automation",
            PasteSource::HeldMessage => "held-message",
        };
        let options = PasteOptions {
            source: format!("{source}:{}", short(task_id)),
            signal: Some(signal.clone()),
            automated: true,
            on_entered,
            ..PasteOptions::default()
        };
        let submitted = self
            .parts
            .terminal
            .submit(session_id, &paste.message, options);
        submitted.await?;
        Ok((InjectionOutcome::Unconfirmed, None))
    }

    /// `awaitQueuedSessionStart`: whether a session that waits for its turn started. It listens from the call on.
    pub fn queued_session_started(
        &self,
        session_id: &str,
        signal: Option<AbortSignal>,
    ) -> LocalBoxFuture<'static, bool> {
        let status = self
            .parts
            .sessions
            .get(session_id)
            .map(|session| session.status);
        let is_aborted = signal.as_ref().is_some_and(AbortSignal::is_aborted);
        if is_aborted || status != Some(SessionStatus::Queued) {
            let has_started = !is_aborted && status == Some(SessionStatus::Running);
            return Box::pin(async move { has_started });
        }
        let (sender, started) = oneshot::channel();
        let mut queued = self.queued.borrow_mut();
        queued.retain(|(_, wait)| wait.is_waited_for());
        let wait = QueuedWait(Rc::new(RefCell::new(Some(sender))));
        queued.push((session_id.to_owned(), wait.clone()));
        drop(queued);
        // It settles in that moment, so a start right after the stop is not an answer any more.
        let listener = signal.map(|signal| signal.on_abort(move || wait.settle(false)));
        Box::pin(async move {
            let _listener = listener;
            started.await.unwrap_or(false)
        })
    }

    fn settle_queued(&self, session_id: &str, has_started: bool) {
        let mut queued = self.queued.borrow_mut();
        let settled: Vec<_> = queued.extract_if(.., |(id, _)| id == session_id).collect();
        drop(queued);
        for (_, wait) in settled {
            wait.settle(has_started);
        }
    }

    /// Hears `session-changed` of the session manager.
    pub fn session_changed(&self, session_id: &str, status: SessionStatus) {
        if status != SessionStatus::Queued {
            self.settle_queued(session_id, status == SessionStatus::Running);
        }
    }

    /// Hears `exit` and `session-removed` of the session manager.
    pub fn session_gone(&self, session_id: &str) {
        self.settle_queued(session_id, false);
    }

    /// `deliverOpeningPromptAndWait`: `None` when the prompt was sent.
    pub async fn deliver_opening_prompt(&self, opening: OpeningPrompt) -> Option<OpeningFailure> {
        let is_single_submit = opening.is_single_submit;
        let signal = opening.signal.clone();
        let task_id = opening.message.task_id.clone();
        let task = short(&task_id);
        let failed = |reason: &str| {
            Some(OpeningFailure {
                is_cancelled: false,
                reason: reason.to_owned(),
            })
        };
        let cancelled = || {
            Some(OpeningFailure {
                is_cancelled: true,
                reason: OPENING_ABORT_REASON.to_owned(),
            })
        };
        match self.try_opening_prompt(opening).await {
            Ok(None) => {
                tracing::info!("[agent-message] Task {task}: opening prompt typed in");
                None
            }
            Ok(Some(OPENING_ABORT_REASON)) => cancelled(),
            Ok(Some(reason)) => {
                tracing::warn!("[agent-message] Task {task}: opening prompt not sent: {reason}");
                failed(reason)
            }
            Err(_) if signal.is_aborted() => cancelled(),
            Err(_) if is_single_submit => {
                tracing::warn!(
                    "[agent-message] Task {task}: the opening prompt could not be confirmed"
                );
                failed("Its first prompt could not be confirmed.")
            }
            Err(error) => {
                tracing::error!(
                    "[agent-message] Task {task}: the opening prompt could not be sent: {error}"
                );
                failed(&format!("Its first prompt could not be sent: {error}"))
            }
        }
    }

    /// Why it was not sent, when no part of the app failed.
    async fn try_opening_prompt(
        &self,
        opening: OpeningPrompt,
    ) -> Result<Option<&'static str>, Failure> {
        const EXITED: &str = "The agent exited before its first prompt was sent.";
        let sessions = &self.parts.sessions;
        let OpeningPrompt {
            message,
            signal,
            is_single_submit,
        } = opening;
        let session_id = &message.session_id;
        if !sessions.agent_ready(session_id).await {
            if !self.is_live(session_id) {
                return Ok(Some(EXITED));
            }
            if is_single_submit {
                return Ok(Some(
                    "The agent did not start in time for its first prompt.",
                ));
            }
        }
        if !sessions
            .input_ready(session_id, OPENING_INPUT_WAIT_MS, &signal)
            .await
        {
            return Ok(Some(if signal.is_aborted() {
                OPENING_ABORT_REASON
            } else if self.is_live(session_id) {
                "The agent did not reach its input box in time for its first prompt."
            } else {
                EXITED
            }));
        }
        let wait = TurnWait {
            signal: signal.clone(),
            timeout_ms: Some(OPENING_SETTLE_WAIT_MS),
            quiet_ms: Some(OPENING_QUIET_MS),
            ..TurnWait::default()
        };
        let completion = self.parts.turns.completion(session_id, wait).await;
        match completion {
            TurnCompletion::Aborted => return Ok(Some(OPENING_ABORT_REASON)),
            TurnCompletion::Exited => return Ok(Some(EXITED)),
            TurnCompletion::Completed | TurnCompletion::Timeout => {}
        }
        let is_ready = completion == TurnCompletion::Completed
            && sessions.is_in_bracketed_paste_mode(session_id);
        if is_single_submit && !is_ready {
            return Ok(Some(
                "The terminal did not become ready for its first prompt.",
            ));
        }
        if is_single_submit || self.should_paste(&message.message) {
            let options = PasteOptions {
                source: format!("automation:{}", short(&message.task_id)),
                signal: Some(signal),
                automated: is_single_submit,
                clearance_timeout_ms: is_single_submit.then_some(OPENING_INPUT_WAIT_MS),
                without_second_enter: is_single_submit,
                ..PasteOptions::default()
            };
            let paste = self
                .parts
                .terminal
                .submit(session_id, &message.message, options);
            paste.await?;
        } else {
            let typed = AgentMessage {
                mode: AutoCommandMode::Immediate,
                freshly_spawned: false,
                ..message
            };
            let delivery = self
                .parts
                .keys
                .deliver(typed, &signal, OPENING_ABORT_REASON);
            delivery.await?;
        }
        Ok(None)
    }
}

impl fmt::Debug for AgentMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AgentMessages")
            .finish_non_exhaustive()
    }
}
