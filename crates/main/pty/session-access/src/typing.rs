//! What types into the terminals that run: the one scheduler, the one paste engine and the notes of what they typed.
//!
//! Each part that types has a trait of its own for the session manager. Here the one manager answers them all, and
//! nothing is decided.

use std::any::Any;
use std::cell::{Cell, OnceCell};
use std::error::Error;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt as _;
use futures_util::future::LocalBoxFuture;
use kangentic_agent_claude::claude::launch::cheap_start::keeps_cheap;
use kangentic_agent_launch::conversation::TranscriptAnchor;
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_analytics::analytics::handled_report::ChokepointReporter;
use kangentic_automations::app::{Failure, PasteErrors};
use kangentic_automations::turn_end::turn_app::{
    AgentMessage, AgentSessions, KeyScheduler, KeysIdle, OnReport, PasteOptions, TerminalPaste,
    TurnCompletion, TurnWait, TurnWaits,
};
use kangentic_automations::turn_end::{self, TypedMessages};
use kangentic_automations::{AbortListener, AbortSignal};
use kangentic_database::SystemStamps;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_ipc_task_handlers::sessions::own_call_turn_wait::OwnCalls;
use kangentic_ipc_task_lifecycle::messages::exit_message_delivery::ExitMessages;
use kangentic_ipc_task_lifecycle::messages::owed_message_delivery::sent_report;
use kangentic_ipc_task_lifecycle::messages::paste_error_message::{
    self as sender_words, translate_paste_submit_error,
};
use kangentic_pty_host::protocol::WriteOrigin;
use kangentic_pty_lifecycle::lifecycle::agent_output_tracker::AGENT_READY_CEILING_MS;
use kangentic_pty_lifecycle::main_thread::MainThread;
use kangentic_pty_lifecycle::terminal_submit::{
    CommandVerifier, EventListener, InjectionCommand, InjectionVerifyMode, KeysClearance,
    OutputSettle, SubmitSessions, TerminalSubmit, TypedOrigin,
};
use kangentic_pty_lifecycle::turn_settled::SessionTurns;
use kangentic_pty_sessions::events::{EventKind, ManagerEvent};
use kangentic_pty_sessions::manager::SessionManager;
use kangentic_pty_sessions::typing::TypingSessions;
use kangentic_pty_sessions::typing::automated_keys::{
    AutomatedKeys, Clearance, KeysReachedPermissionPromptError,
};
use kangentic_pty_sessions::typing::output_settle::{SettleOptions, wait_for_output_settle};
use kangentic_pty_sessions::typing::paste_engine::{
    self, PasteEngine, PasteError, PasteFailure, PasteHeldStage, PasteSubmitError,
    SubmissionVerifier,
};
use kangentic_shared_types::{
    ActivityState, Session, SessionEvent, SessionStatus, SubmissionContext,
};
use kangentic_transition_engine::main_thread::{self as transitions, Listening};
use kangentic_transition_engine::messages::paint_give_up::PAINT_GIVE_UP;
use kangentic_transition_engine::messages::terminal_submit_scheduler::{
    IdleWait, InjectionReport, ScheduleKeystrokesOptions, SchedulerSessions, StatusListener,
    TerminalSubmitScheduler,
};
use kangentic_transition_engine::messages::turn_completion::{
    self, ActivityListener, SessionListener, TurnCompletionOptions, TurnSessions,
    wait_for_turn_completion,
};
use kangentic_workflows::app::Databases;
use tokio_util::sync::CancellationToken;

/// The sessions that run, for everything that types. A copy is the same one.
#[derive(Clone)]
pub struct LiveTyping {
    pub manager: Rc<SessionManager>,
    /// The app has one, and the session manager forgets its sessions in it.
    pub keys: Rc<AutomatedKeys>,
    pub main: MainThread,
    /// The sessions whose own call the app answers right now.
    pub own_calls: OwnCalls,
    /// Whether a line that gives an agent another model or effort is refused, as in a preview with real agents.
    pub stays_cheap: bool,
}

/// Refuses a line that gives an agent another model or effort.
fn check_cheap(typed: &str) -> Result<(), Caught> {
    if keeps_cheap(typed) {
        return Ok(());
    }
    tracing::warn!("[preview] a change of the model or the effort was not typed");
    let error = CaughtError {
        name: Some("Error".to_owned()),
        message: "This preview keeps its agents on the cheapest model at the lowest effort"
            .to_owned(),
        ..CaughtError::default()
    };
    let facts = Facts {
        error,
        is_user_configuration: true,
        ..Facts::default()
    };
    Err(Caught::new(facts, None))
}

/// A time that came as a count of milliseconds. One that is no time is none.
pub fn milliseconds(count: f64) -> Duration {
    Duration::try_from_secs_f64(count / 1000.0).unwrap_or_default()
}

/// A signal as a token, for as long as this value is there.
pub struct TokenOf {
    pub token: CancellationToken,
    _listener: AbortListener,
}

impl From<&AbortSignal> for TokenOf {
    fn from(signal: &AbortSignal) -> Self {
        let token = CancellationToken::new();
        if signal.is_aborted() {
            token.cancel();
        }
        let stopped = token.clone();
        Self {
            token,
            _listener: signal.on_abort(move || stopped.cancel()),
        }
    }
}

/// `work`, which begins now, with the token it looks at kept until it is done.
fn with_token<T: 'static>(
    signal: &AbortSignal,
    work: impl FnOnce(CancellationToken) -> LocalBoxFuture<'static, T>,
) -> LocalBoxFuture<'static, T> {
    let token = TokenOf::from(signal);
    let work = work(token.token.clone());
    Box::pin(async move {
        let _token = token;
        work.await
    })
}

impl LiveTyping {
    fn typing_sessions(&self) -> Rc<dyn TypingSessions> {
        self.manager.clone()
    }

    fn on(&self, kind: EventKind, listener: impl Fn(&ManagerEvent) + 'static) -> Listening {
        Box::new(self.manager.events().on(kind, listener))
    }

    fn activity_of(&self, session_id: &str) -> Option<ActivityState> {
        self.manager.shown_activity(session_id)
    }

    fn is_held(&self, session_id: &str) -> bool {
        self.manager
            .telemetry()
            .is_turn_held_by_background_work(session_id)
    }

    /// The main thread as the engine has it.
    fn thread_of_engine(&self) -> transitions::MainThread {
        let main = self.main.clone();
        transitions::MainThread {
            timers: Rc::clone(&self.main.timers),
            spawn: Rc::new(move |work| main.tasks.spawn(work)),
        }
    }
}

impl SessionTurns for LiveTyping {
    fn activity(&self, session_id: &str) -> Option<ActivityState> {
        self.activity_of(session_id)
    }

    fn is_turn_held_by_background_work(&self, session_id: &str) -> bool {
        self.is_held(session_id)
    }
}

impl TurnSessions for LiveTyping {
    fn activity(&self, session_id: &str) -> Option<ActivityState> {
        self.activity_of(session_id)
    }

    fn is_turn_held_by_background_work(&self, session_id: &str) -> bool {
        self.is_held(session_id)
    }

    fn on_activity(&self, listener: ActivityListener) -> Listening {
        self.on(EventKind::Activity, move |event| {
            if let ManagerEvent::Activity {
                session_id,
                activity,
                ..
            } = event
            {
                listener(session_id, *activity);
            }
        })
    }

    fn on_output_seen(&self, listener: SessionListener) -> Listening {
        self.on(EventKind::OutputSeen, move |event| {
            if let ManagerEvent::OutputSeen { session_id } = event {
                listener(session_id);
            }
        })
    }

    fn on_exit(&self, listener: SessionListener) -> Listening {
        self.on(EventKind::Exit, move |event| {
            if let ManagerEvent::Exit { session_id, .. } = event {
                listener(session_id);
            }
        })
    }
}

impl turn_end::TurnSessions for LiveTyping {
    fn current_work_serial(&self, session_id: &str) -> Option<f64> {
        self.manager
            .telemetry()
            .work_serial(session_id)
            .map(f64::from)
    }

    fn is_latest_turn(&self, session_id: &str, work_serial: f64) -> bool {
        turn_end::TurnSessions::current_work_serial(self, session_id) == Some(work_serial)
    }

    fn is_internal_event(&self, session_id: &str, event: &SessionEvent) -> bool {
        self.manager
            .telemetry()
            .is_internal_agent_event(session_id, event)
    }

    fn had_left_plan_mode_by(&self, session_id: &str, at_ms: f64) -> bool {
        self.manager
            .telemetry()
            .had_left_plan_mode_by(session_id, at_ms)
    }

    fn is_in_own_call(&self, session_id: &str) -> bool {
        self.own_calls.is_in_own_call(session_id)
    }
}

impl SchedulerSessions for LiveTyping {
    fn status(&self, session_id: &str) -> Option<SessionStatus> {
        Some(self.manager.sessions().session(session_id)?.status)
    }

    fn is_agent_launching(&self, session_id: &str) -> bool {
        self.manager.is_agent_launching(session_id)
    }

    fn await_agent_launched(
        &self,
        session_id: &str,
        timeout: Duration,
        signal: CancellationToken,
    ) -> LocalBoxFuture<'static, bool> {
        self.manager
            .await_agent_launched(session_id, timeout, Some(signal))
            .boxed_local()
    }

    fn read_pending_draft(
        &self,
        session_id: &str,
    ) -> LocalBoxFuture<'static, Result<Option<String>, Caught>> {
        self.manager
            .read_pending_draft(session_id)
            .map(Ok)
            .boxed_local()
    }

    fn on_session_changed(&self, listener: StatusListener) -> Listening {
        self.on(EventKind::SessionChanged, move |event| {
            if let ManagerEvent::SessionChanged {
                session_id,
                session,
            } = event
            {
                listener(session_id, &session.status);
            }
        })
    }
}

impl SubmitSessions for LiveTyping {
    fn mark_user_input(&self, session_id: &str, message_sent: bool) {
        if message_sent {
            self.manager.mark_user_message(session_id);
        } else {
            self.manager.mark_user_input(session_id);
        }
    }

    fn mark_system_submit(&self, session_id: &str) {
        self.manager.mark_system_submit(session_id);
    }

    fn write(&self, session_id: &str, data: &str) -> Result<(), Caught> {
        if self.stays_cheap {
            check_cheap(data)?;
        }
        self.manager.write(session_id, data, WriteOrigin::System);
        Ok(())
    }

    fn drain(&self, session_id: &str) -> LocalBoxFuture<'static, Result<(), Caught>> {
        self.manager.drain(session_id).map(Ok).boxed_local()
    }

    fn subscribe_data_tap(&self, session_id: &str) -> Box<dyn Any> {
        Box::new(self.manager.tap_output(session_id))
    }

    fn on_event(&self, listener: EventListener) -> Box<dyn Any> {
        self.on(EventKind::Event, move |event| {
            if let ManagerEvent::Event { session_id, event } = event {
                listener(session_id, event);
            }
        })
    }

    fn wait_for_output_settle(
        &self,
        session_id: &str,
        settle: OutputSettle,
    ) -> LocalBoxFuture<'static, ()> {
        let options = SettleOptions {
            idle: settle.idle,
            cap: settle.cap,
            ..SettleOptions::default()
        };
        let sessions: &SessionManager = &self.manager;
        // Whoever gives the wait up drops it.
        let never = CancellationToken::new();
        let settled =
            wait_for_output_settle(&self.main.timers, sessions, session_id, options, &never);
        Box::pin(settled.map(drop))
    }

    fn wait_until_automated_keys_clear(
        &self,
        session_id: &str,
        source: &str,
    ) -> LocalBoxFuture<'static, KeysClearance> {
        let clear = AutomatedKeys::wait_until_clear(
            Rc::clone(&self.keys),
            self.main.clone(),
            self.typing_sessions(),
            session_id.to_owned(),
            source.to_owned(),
            None,
        );
        Box::pin(clear.map(|cleared| match cleared {
            Clearance::Clear => KeysClearance::Clear,
            // It has no limit and nobody stops it, so only the session's end is left.
            Clearance::Exited | Clearance::Timeout | Clearance::Aborted => KeysClearance::Exited,
        }))
    }
}

impl AgentSessions for LiveTyping {
    fn get(&self, session_id: &str) -> Option<Session> {
        self.manager.sessions().session(session_id)
    }

    fn find_live_by_task(&self, task_id: &str) -> Option<Session> {
        self.manager.find_live_session_by_task_id(task_id)
    }

    fn is_writable(&self, session_id: &str) -> bool {
        self.manager.is_writable(session_id)
    }

    fn is_agent_starting(&self, session_id: &str) -> bool {
        self.manager.agent_start_pending(session_id)
    }

    fn agent_name(&self, session_id: &str) -> Option<String> {
        self.manager.sessions().session_agent_name(session_id)
    }

    fn command_folder(&self, session_id: &str) -> Option<String> {
        self.manager.command_cwd(session_id)
    }

    fn queues_paste_mid_turn(&self, session_id: &str) -> bool {
        self.manager.paste_queues_mid_turn(session_id)
    }

    fn is_in_bracketed_paste_mode(&self, session_id: &str) -> bool {
        self.manager.bracketed_paste_mode(session_id) == Some(true)
    }

    fn agent_launched(
        &self,
        session_id: &str,
        timeout_ms: f64,
        signal: &AbortSignal,
    ) -> LocalBoxFuture<'static, bool> {
        with_token(signal, |token| {
            self.manager
                .await_agent_launched(session_id, milliseconds(timeout_ms), Some(token))
                .boxed_local()
        })
    }

    fn agent_ready(&self, session_id: &str) -> LocalBoxFuture<'static, bool> {
        let ceiling = Duration::from_millis(AGENT_READY_CEILING_MS);
        self.manager
            .await_agent_ready(session_id, ceiling)
            .boxed_local()
    }

    fn input_ready(
        &self,
        session_id: &str,
        timeout_ms: f64,
        signal: &AbortSignal,
    ) -> LocalBoxFuture<'static, bool> {
        with_token(signal, |token| {
            self.manager
                .await_input_ready(session_id, milliseconds(timeout_ms), Some(token))
                .boxed_local()
        })
    }

    fn read_pending_draft(
        &self,
        session_id: &str,
    ) -> LocalBoxFuture<'static, Result<Option<String>, Failure>> {
        self.manager
            .read_pending_draft(session_id)
            .map(Ok)
            .boxed_local()
    }

    fn current_turn_anchor(&self, session_id: &str) -> Option<TranscriptAnchor> {
        self.manager.current_turn_anchor(session_id)
    }
}

impl TurnWaits for LiveTyping {
    fn completion(
        &self,
        session_id: &str,
        wait: TurnWait,
    ) -> LocalBoxFuture<'static, TurnCompletion> {
        let sessions: Rc<dyn TurnSessions> = Rc::new(self.clone());
        let main = self.thread_of_engine();
        let otherwise = TurnCompletionOptions::default();
        let ended = with_token(&wait.signal, |signal| {
            let options = TurnCompletionOptions {
                quiet: wait.quiet_ms.map_or(otherwise.quiet, milliseconds),
                timeout: wait.timeout_ms.map_or(otherwise.timeout, milliseconds),
                signal,
                accept_held: wait.accept_held,
                idle_without_quiet: wait.idle_without_quiet_ms.map(milliseconds),
            };
            wait_for_turn_completion(&main, &sessions, session_id, options)
        });
        Box::pin(ended.map(|ended| match ended {
            turn_completion::TurnCompletion::Completed => TurnCompletion::Completed,
            turn_completion::TurnCompletion::Timeout => TurnCompletion::Timeout,
            turn_completion::TurnCompletion::Exited => TurnCompletion::Exited,
            turn_completion::TurnCompletion::Aborted => TurnCompletion::Aborted,
        }))
    }

    fn paint_give_up_ms(&self) -> f64 {
        PAINT_GIVE_UP.as_secs_f64() * 1000.0
    }
}

/// `terminalSubmitScheduler`, and `exit-message-delivery.ts` above it.
pub struct LiveKeys {
    pub scheduler: Rc<TerminalSubmitScheduler>,
}

impl KeyScheduler for LiveKeys {
    fn schedule(&self, message: AgentMessage, on_outcome: OnReport) {
        let command = InjectionCommand {
            text: message.message,
            verify: InjectionVerifyMode::Submitted,
            escalatable: None,
        };
        // One burst has one report.
        let on_outcome = Cell::new(Some(on_outcome));
        let options = ScheduleKeystrokesOptions {
            freshly_spawned: message.freshly_spawned,
            verifier: message.verifier,
            mode: Some(message.mode),
            on_outcome: Some(Rc::new(move |report: InjectionReport| {
                if let Some(on_outcome) = on_outcome.take() {
                    on_outcome(&sent_report(&report));
                }
            })),
            ..ScheduleKeystrokesOptions::default()
        };
        self.scheduler.schedule_keystrokes(
            &message.task_id,
            &message.session_id,
            &[command],
            options,
        );
    }

    fn deliver(
        &self,
        message: AgentMessage,
        signal: &AbortSignal,
        abort_reason: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let messages = ExitMessages {
            scheduler: Rc::clone(&self.scheduler),
            permission_prompt_reached: Rc::new(|| KeysReachedPermissionPromptError.into()),
        };
        messages.deliver(&message, signal, Some(abort_reason))
    }

    fn has_pending(&self, task_id: &str) -> bool {
        self.scheduler.has_pending(task_id)
    }

    fn idle(
        &self,
        task_id: &str,
        timeout_ms: f64,
        signal: &AbortSignal,
    ) -> LocalBoxFuture<'static, KeysIdle> {
        let (scheduler, task_id) = (Rc::clone(&self.scheduler), task_id.to_owned());
        with_token(signal, |token| {
            Box::pin(async move {
                match scheduler
                    .await_idle(&task_id, milliseconds(timeout_ms), &token)
                    .await
                {
                    IdleWait::Idle => KeysIdle::Idle,
                    IdleWait::Timeout => KeysIdle::Timeout,
                    IdleWait::Aborted => KeysIdle::Aborted,
                }
            })
        })
    }
}

/// `terminalSubmit`
#[derive(Clone)]
pub struct LivePaste(pub Rc<TerminalSubmit<PasteEngine>>);

/// The paste engine only says that it was a paste. No agent of 0.74.0 has a verifier for one.
fn verifier_of_paste(verifier: CommandVerifier, text: String) -> SubmissionVerifier {
    Rc::new(move |_: SubmissionContext| verifier(&text, 0.0, InjectionVerifyMode::Submitted))
}

impl TerminalPaste for LivePaste {
    fn submit(
        &self,
        session_id: &str,
        content: &str,
        options: PasteOptions,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let token = options.signal.as_ref().map(TokenOf::from);
        let origin = if options.is_from_person {
            TypedOrigin::Person
        } else {
            TypedOrigin::Kangentic
        };
        let options = paste_engine::PasteOptions {
            // Both are what the paste does anyway.
            bracketed: true,
            signal: token.as_ref().map(|token| token.token.clone()),
            source: Some(options.source),
            verifier: options
                .verifier
                .map(|verifier| verifier_of_paste(verifier, content.to_owned())),
            retry_enter: !options.without_second_enter,
            automated: options.automated,
            clearance_timeout: options.clearance_timeout_ms.map(milliseconds),
            on_entered: options.on_entered,
            ..paste_engine::PasteOptions::default()
        };
        let (typing, session_id, content) = (
            Rc::clone(&self.0),
            session_id.to_owned(),
            content.to_owned(),
        );
        Box::pin(async move {
            let _token = token;
            let pasted = typing
                .submit_content(&session_id, &content, origin, options)
                .await;
            pasted.map_err(Failure::from)
        })
    }
}

/// The paste of a preview with real agents. A message is pasted and not typed, and `/model` works in one too.
struct CheapPaste(Rc<dyn TerminalPaste>);

impl TerminalPaste for CheapPaste {
    fn submit(
        &self,
        session_id: &str,
        content: &str,
        options: PasteOptions,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        match check_cheap(content) {
            Ok(()) => self.0.submit(session_id, content, options),
            Err(refused) => Box::pin(async move { Err(refused.into()) }),
        }
    }
}

/// `paste-engine.ts`, for whoever has only the error.
pub struct LivePasteErrors;

fn paste_failure<'a>(error: &'a (dyn Error + 'static)) -> Option<&'a PasteSubmitError> {
    match error.downcast_ref::<PasteError>() {
        Some(PasteError::Submit(error)) => Some(error),
        Some(PasteError::Verifier(_)) => None,
        None => error.downcast_ref(),
    }
}

/// Whether it is certain that no key of the message reached the terminal.
const fn typed_nothing(failure: &PasteFailure) -> bool {
    matches!(
        failure,
        PasteFailure::Aborted { before_write: true }
            | PasteFailure::Held {
                stage: PasteHeldStage::Writing,
                ..
            }
    )
}

/// What whoever sent the message reads. `message` is the text of the error for the log.
fn words_for_sender(failure: &PasteFailure, message: &str) -> &'static str {
    let (code, held_reason) = match failure {
        PasteFailure::Aborted { .. } => (sender_words::PasteFailure::Aborted, None),
        PasteFailure::Timeout => (sender_words::PasteFailure::Timeout, None),
        PasteFailure::NoSubmissionEvidence(_) => {
            (sender_words::PasteFailure::NoSubmissionEvidence, None)
        }
        PasteFailure::Held { reason, .. } => {
            (sender_words::PasteFailure::Held, Some(reason.as_str()))
        }
    };
    translate_paste_submit_error(code, message, held_reason)
}

impl PasteErrors for LivePasteErrors {
    fn user_facing_detail(&self, error: &(dyn Error + 'static)) -> Option<String> {
        paste_failure(error).map(|error| error.failure.detail())
    }

    fn wrote_nothing(&self, error: &(dyn Error + 'static)) -> bool {
        paste_failure(error).is_some_and(|error| typed_nothing(&error.failure))
    }

    fn reached_permission_prompt(&self, error: &(dyn Error + 'static)) -> bool {
        error.is::<KeysReachedPermissionPromptError>()
    }

    fn sender_message(&self, error: &(dyn Error + 'static)) -> Option<String> {
        let error = paste_failure(error)?;
        Some(words_for_sender(&error.failure, &error.to_string()).to_owned())
    }
}

/// Everything that types, made once.
pub struct TypingParts {
    pub sessions: Rc<LiveTyping>,
    pub scheduler: Rc<TerminalSubmitScheduler>,
    pub paste: LivePaste,
    /// What the app itself typed into each session.
    pub typed: Rc<TypedMessages>,
}

impl TypingParts {
    /// `reporter` is the session manager's.
    pub fn new(
        sessions: LiveTyping,
        databases: Rc<dyn Databases>,
        reporter: Arc<ChokepointReporter>,
    ) -> Self {
        let sessions = Rc::new(sessions);
        let typed = TypedMessages::new(databases, sessions.clone(), Rc::new(SystemStamps));
        let (recorded, failed) = (Rc::clone(&typed), Rc::clone(&typed));
        let paste = Rc::new(TerminalSubmit {
            main: sessions.main.clone(),
            sessions: sessions.clone(),
            paste_engine: PasteEngine {
                main: sessions.main.clone(),
                sessions: sessions.typing_sessions(),
                keys: Rc::clone(&sessions.keys),
            },
            record_typed: Some(Box::new(move |session_id, text| {
                recorded.record(session_id, text);
                Ok(())
            })),
            record_not_delivered: Some(Box::new(move |session_id, text| {
                failed.record_failed(session_id, text);
                Ok(())
            })),
            reporter,
        });
        let scheduler = TerminalSubmitScheduler::new(
            sessions.thread_of_engine(),
            sessions.clone(),
            Rc::new(Rc::clone(&paste)),
        );
        Self {
            sessions,
            scheduler,
            paste: LivePaste(paste),
            typed,
        }
    }

    /// The paste for every part that sends a message.
    pub fn paste_for_all(&self) -> Rc<dyn TerminalPaste> {
        let paste = Rc::new(self.paste.clone());
        if self.sessions.stays_cheap {
            Rc::new(CheapPaste(paste))
        } else {
            paste
        }
    }
}

/// A part that exists only once others that already hold this do.
pub type Later<T> = Rc<OnceCell<T>>;

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use kangentic_pty_lifecycle::terminal_submit::SESSION_EXITED_REASON;
    use kangentic_pty_sessions::typing::paste_engine::{
        PasteFailureFacts, PasteFailureReason, PasteOutputBucket,
    };

    use super::*;

    /// Notes what it was given.
    #[derive(Default)]
    struct Pasted(RefCell<Vec<String>>);

    impl TerminalPaste for Pasted {
        fn submit(
            &self,
            _session_id: &str,
            content: &str,
            _options: PasteOptions,
        ) -> LocalBoxFuture<'static, Result<(), Failure>> {
            self.0.borrow_mut().push(content.to_owned());
            Box::pin(async { Ok(()) })
        }
    }

    #[test]
    fn a_real_agent_gets_no_larger_model_by_a_message() {
        let pasted = Rc::new(Pasted::default());
        let paste = CheapPaste(pasted.clone());
        let send = |content: &str| {
            let sent = paste.submit("1", content, PasteOptions::default());
            sent.now_or_never().expect("nothing waits here")
        };
        assert!(send("use /model opus for it").is_ok());
        assert!(send("/model haiku").is_ok());
        for refused in ["/model opus", "/effort max", "/plan"] {
            let error = send(refused).unwrap_err().to_string();
            assert!(error.contains("the cheapest model"), "{refused}: {error}");
        }
        assert_eq!(pasted.0.take(), ["use /model opus for it", "/model haiku"]);
    }

    /// Another text or time would look for a message that nobody sent, and the paste would press Enter again.
    #[test]
    fn a_paste_is_checked_by_its_own_text_from_the_start_of_the_transcript() {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&asked);
        let verifier: CommandVerifier = Rc::new(move |text: &str, since: f64, mode| {
            let is_submitted = mode == InjectionVerifyMode::Submitted;
            let call = (text.to_owned(), since.to_bits(), is_submitted);
            seen.borrow_mut().push(call);
            Box::pin(async { Ok(true) })
        });
        let verifier = verifier_of_paste(verifier, "Paint the door".to_owned());
        let answer = verifier(SubmissionContext::Paste).now_or_never();
        assert!(matches!(answer, Some(Ok(true))));
        let expected = [("Paint the door".to_owned(), 0.0_f64.to_bits(), true)];
        assert_eq!(*asked.borrow(), expected);
    }

    fn held(reason: &str, stage: PasteHeldStage) -> PasteFailure {
        PasteFailure::Held {
            reason: reason.to_owned(),
            stage,
        }
    }

    fn no_evidence() -> PasteFailure {
        PasteFailure::NoSubmissionEvidence(PasteFailureFacts {
            reason: PasteFailureReason::NoSignal,
            retried: true,
            first_window_takes_data: true,
            paste_mode_off: false,
            settle_output: false,
            first_window_bytes: PasteOutputBucket::None,
            retry_window_bytes: None,
        })
    }

    /// A message that may be in the terminal is not sent a second time.
    #[test]
    fn only_a_paste_that_stopped_before_its_first_key_wrote_nothing() {
        for (failure, wrote_nothing) in [
            (PasteFailure::Aborted { before_write: true }, true),
            (held("a prompt", PasteHeldStage::Writing), true),
            (
                PasteFailure::Aborted {
                    before_write: false,
                },
                false,
            ),
            (held("a prompt", PasteHeldStage::Enter), false),
            (held("a prompt", PasteHeldStage::RetryEnter), false),
            (PasteFailure::Timeout, false),
            (no_evidence(), false),
        ] {
            assert_eq!(typed_nothing(&failure), wrote_nothing, "{failure:?}");
        }
    }

    #[test]
    fn the_sender_of_a_message_reads_what_became_of_it() {
        const ENTER: &str = "Paste landed but Enter did not submit. \
            Press Enter in the terminal to submit.";
        const PROMPT: &str = "Agent has a permission prompt or modal open. \
            Resolve it in the terminal, then send again.";
        const EXITED: &str = "The agent exited before it took the message. Send it again.";
        let exited = held(SESSION_EXITED_REASON, PasteHeldStage::Writing);
        let waits = held("a prompt is open", PasteHeldStage::Writing);
        let aborted = PasteFailure::Aborted { before_write: true };
        let busy = "Paste timed out - the agent may be busy. Try again.";
        for (failure, message, words) in [
            (PasteFailure::Timeout, "", busy),
            (no_evidence(), "no output", ENTER),
            (no_evidence(), "it left bracketed-paste mode", PROMPT),
            (exited, "", EXITED),
            (waits, "", "Paste was cancelled."),
            (aborted, "", "Paste was cancelled."),
        ] {
            assert_eq!(words_for_sender(&failure, message), words, "{failure:?}");
        }
    }

    /// Keys at a permission prompt may have answered it, so that error has a name of its own.
    #[test]
    fn only_an_error_of_the_paste_itself_has_words_for_the_sender() {
        let checked = PasteError::Verifier(Caught::named("Error", "no transcript"));
        let prompt = KeysReachedPermissionPromptError;
        let other = std::io::Error::other("the disk is full");
        let errors: [(&(dyn Error + 'static), bool); 3] =
            [(&checked, false), (&prompt, true), (&other, false)];
        for (error, reached_prompt) in errors {
            assert_eq!(
                LivePasteErrors.reached_permission_prompt(error),
                reached_prompt,
                "{error}"
            );
            assert!(!LivePasteErrors.wrote_nothing(error), "{error}");
            assert_eq!(LivePasteErrors.sender_message(error), None, "{error}");
            assert_eq!(LivePasteErrors.user_facing_detail(error), None, "{error}");
        }
    }
}
