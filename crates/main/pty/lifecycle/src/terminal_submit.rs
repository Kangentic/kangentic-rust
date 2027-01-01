//! Typing into a running agent for the app: a message is pasted, and a command is typed key by key.
//!
//! A command is typed, and its Enter pressed, only while the agent can take keys. A permission prompt would
//! take them as its answer. Whether an Enter landed is read from the agent's conversation or from its prompt
//! hook, and one that did not is pressed again.

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::Timers;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::ChokepointReporter;
use kangentic_shared_domain::utils::sanitize_for_pty;
use kangentic_shared_types::{EventType, IdleReason, Number, PromptReason, SessionEvent};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::main_thread::{MainThread, iso_text};
use crate::readers::{at_stage, logged, short};

/// The output has been quiet for this long: the agent has drawn what was typed.
const SETTLE_IDLE: Duration = Duration::from_millis(150);
/// The same after a slash command, whose list of commands is drawn later.
const SLASH_PICKER_IDLE: Duration = Duration::from_millis(400);
const SETTLE_CAP: Duration = Duration::from_millis(1200);
/// After the Enter of a command that nothing can confirm.
const UNVERIFIED_SETTLE_CAP: Duration = Duration::from_millis(800);
const ESC_SETTLE_CAP: Duration = Duration::from_millis(400);
const VERIFY_POLL: Duration = Duration::from_millis(25);
/// How long one Enter is given before the next.
const VERIFY_WINDOW_MS: f64 = 400.0;
const MAX_SUBMIT_ATTEMPTS: u32 = 5;
/// After the last Enter: 2 seconds for a conversation file that is written late, and 8 for a command the
/// agent queued behind its turn. Nothing is pressed any more.
const LAST_GRACE_MS: f64 = 10_000.0;
/// A hook's clock can be this far ahead.
const PROMPT_ANSWER_SKEW_MS: f64 = 100.0;
/// A permission hook that comes later than this after an Enter is not of a prompt the Enter met.
const PROMPT_ANSWER_WINDOW_MS: f64 = 2000.0;

/// Ctrl+U, which empties the prompt. Ctrl+C would end the agent when pressed twice.
const CLEAR_LINE: &str = "\x15";
const ESC: &str = "\x1b";
const ENTER: &str = "\r";

/// Why keys were held for good. `paste-engine` has this text too, and uses this one.
pub const SESSION_EXITED_REASON: &str = "the session exited";

/// How surely the delivery of a command can be confirmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InjectionVerifyMode {
    /// The app wrote the command, so the conversation has to hold exactly it, with its arguments.
    CommandMatch,
    /// The user wrote it. Exactly this text has to have become a message.
    Submitted,
    /// The agent has nothing that could confirm it.
    None,
}

/// A command, and how its delivery can be confirmed.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct InjectionCommand {
    pub text: String,
    pub verify: InjectionVerifyMode,
    /// Whether a restart may follow when this command is not confirmed. A missing answer means yes.
    #[serde(default)]
    pub escalatable: Option<bool>,
}

impl From<&str> for InjectionCommand {
    fn from(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            verify: InjectionVerifyMode::None,
            escalatable: None,
        }
    }
}

/// Whether the agent's conversation shows the command, given when its first Enter was pressed.
pub type CommandVerifier =
    Rc<dyn Fn(&str, f64, InjectionVerifyMode) -> LocalBoxFuture<'static, Result<bool, Caught>>>;

/// Who wrote a text that is typed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TypedOrigin {
    /// The app. The text is noted, so that it is never read as something the user said.
    #[default]
    Kangentic,
    /// A person, through the app.
    Person,
}

/// Told a session and its event.
pub type EventListener = Rc<dyn Fn(&str, &SessionEvent)>;

/// Notes a text for a session.
pub type TypedTextRecorder = Box<dyn Fn(&str, &str) -> Result<(), Caught>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum InjectionOutcome {
    /// Every command that could be checked was seen.
    Confirmed,
    /// Nothing could be checked. This is no failure.
    Unconfirmed,
    /// A command that could be checked was not seen, or the keys were held for good.
    Failed,
    Aborted,
}

/// What became of one command.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandDelivery {
    pub text: String,
    /// When its first Enter was pressed. A later check has to use this time too.
    pub first_sent_at: Option<Number>,
    pub confirmed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubmitKeystrokesResult {
    pub outcome: InjectionOutcome,
    /// The commands that could be checked and were never confirmed.
    pub unconfirmed_commands: Vec<String>,
    /// One for each command that was typed, in order.
    pub deliveries: Vec<CommandDelivery>,
    /// What the user had typed and not sent, when it was cleared.
    pub discarded_draft: Option<String>,
    /// Always `false`, as in the original.
    pub interrupted_turn: bool,
    /// Why the keys were held for good.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub held_by: Option<String>,
    /// An Enter most likely answered a permission prompt.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub reached_permission_prompt: bool,
}

#[derive(Clone, Default)]
pub struct SubmitKeystrokesOptions {
    pub origin: TypedOrigin,
    /// Whether the prompt is cleared first. The name is the original's. It has not sent Ctrl+C for long.
    pub send_ctrl_c: Option<bool>,
    pub freshly_spawned: bool,
    /// What the user has typed and not sent.
    pub pending_draft: Option<String>,
    /// A turn is running, which an Esc would end.
    pub interrupting_turn: bool,
    pub verifier: Option<CommandVerifier>,
    pub signal: Option<CancellationToken>,
    /// Who asks, for the log.
    pub source: Option<String>,
}

/// How long to wait for the output to go quiet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutputSettle {
    pub idle: Duration,
    /// The wait ends by now, quiet or not.
    pub cap: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeysClearance {
    Clear,
    Exited,
}

/// What typing asks of the session manager. A wait given up here is a dropped future, where the original
/// passes an `AbortSignal`.
pub trait SubmitSessions {
    /// The user acted in the terminal. `message_sent` says that it was a message.
    fn mark_user_input(&self, session_id: &str, message_sent: bool);

    /// The next submit is the app's.
    fn mark_system_submit(&self, session_id: &str);

    /// # Errors
    /// When the terminal takes no input any more.
    fn write(&self, session_id: &str, data: &str) -> Result<(), Caught>;

    /// Done once everything written has reached the terminal.
    fn drain(&self, session_id: &str) -> LocalBoxFuture<'static, Result<(), Caught>>;

    /// Has the terminal host send the session's output, until the answer is dropped.
    fn subscribe_data_tap(&self, session_id: &str) -> Box<dyn Any>;

    /// Tells every session's events, until the answer is dropped.
    fn on_event(&self, listener: EventListener) -> Box<dyn Any>;

    /// `waitForOutputSettle` on `data-tap`, with no floor and no text to wait for.
    fn wait_for_output_settle(
        &self,
        session_id: &str,
        settle: OutputSettle,
    ) -> LocalBoxFuture<'static, ()>;

    /// `waitUntilAutomatedKeysClear`
    fn wait_until_automated_keys_clear(
        &self,
        session_id: &str,
        source: &str,
    ) -> LocalBoxFuture<'static, KeysClearance>;
}

/// `PasteEngine`, whose options and failures pass through here unread.
pub trait PasteEngine {
    type SubmitOptions;
    type PasteOptions;
    type Error;

    fn paste_and_submit<'a>(
        &'a self,
        session_id: &'a str,
        text: &'a str,
        origin: TypedOrigin,
        options: Self::SubmitOptions,
    ) -> LocalBoxFuture<'a, Result<(), Self::Error>>;

    /// Pastes without an Enter.
    fn paste<'a>(
        &'a self,
        session_id: &'a str,
        packets: &'a [String],
        options: Self::PasteOptions,
    ) -> LocalBoxFuture<'a, Result<(), Self::Error>>;
}

pub struct TerminalSubmit<Engine> {
    pub main: MainThread,
    pub sessions: Rc<dyn SubmitSessions>,
    pub paste_engine: Engine,
    /// Told of every text of the app, before it is typed.
    pub record_typed: Option<TypedTextRecorder>,
    /// Told of the ones that did not arrive.
    pub record_not_delivered: Option<TypedTextRecorder>,
    /// The session manager's.
    pub reporter: Arc<ChokepointReporter>,
}

impl<Engine: PasteEngine> TerminalSubmit<Engine> {
    /// Pastes a message and sends it.
    ///
    /// # Errors
    /// The paste engine's.
    pub async fn submit_content(
        &self,
        session_id: &str,
        text: &str,
        origin: TypedOrigin,
        options: Engine::SubmitOptions,
    ) -> Result<(), Engine::Error> {
        self.sessions.mark_user_input(session_id, true);
        self.note_typed(session_id, &[text], origin);
        let pasted = self
            .paste_engine
            .paste_and_submit(session_id, text, origin, options)
            .await;
        if pasted.is_err() {
            self.note_not_delivered(session_id, &[text], origin);
        }
        pasted
    }

    /// Pastes without sending.
    ///
    /// # Errors
    /// The paste engine's.
    pub async fn paste_content(
        &self,
        session_id: &str,
        packets: &[String],
        options: Engine::PasteOptions,
    ) -> Result<(), Engine::Error> {
        self.sessions.mark_user_input(session_id, false);
        self.paste_engine.paste(session_id, packets, options).await
    }

    /// Types each command and presses its Enter.
    ///
    /// # Errors
    /// When the terminal takes no input any more, or the verifier fails.
    pub async fn submit_keystrokes(
        &self,
        session_id: &str,
        commands: &[InjectionCommand],
        options: SubmitKeystrokesOptions,
    ) -> Result<SubmitKeystrokesResult, Caught> {
        let commands = normalize_commands(commands);
        let texts: Vec<&str> = commands
            .iter()
            .map(|command| command.text.as_str())
            .collect();
        let origin = options.origin;
        self.note_typed(session_id, &texts, origin);
        let typed = self.type_keystrokes(session_id, &commands, options).await;
        match &typed {
            Ok(result) if result.outcome == InjectionOutcome::Failed => {
                let unconfirmed: Vec<_> = result
                    .unconfirmed_commands
                    .iter()
                    .map(String::as_str)
                    .collect();
                self.note_not_delivered(session_id, &unconfirmed, origin);
            }
            Ok(_) => {}
            Err(_) => self.note_not_delivered(session_id, &texts, origin),
        }
        typed
    }

    async fn type_keystrokes(
        &self,
        session_id: &str,
        commands: &[InjectionCommand],
        options: SubmitKeystrokesOptions,
    ) -> Result<SubmitKeystrokesResult, Caught> {
        let source = options.source.as_deref().unwrap_or("unknown");
        if commands.is_empty() {
            return Ok(SubmitKeystrokesResult::new(InjectionOutcome::Unconfirmed));
        }
        let pending_draft = options.pending_draft.filter(|draft| !draft.is_empty());
        let clears = options
            .send_ctrl_c
            .unwrap_or(!options.freshly_spawned || pending_draft.is_some());
        let hooks = Rc::new(HookTimes::default());
        let _listening = self
            .sessions
            .on_event(hooks.clone().listener(session_id, self.main.timers.clone()));
        let mut burst = Burst {
            main: &self.main,
            sessions: &*self.sessions,
            session_id,
            source,
            signal: options.signal.unwrap_or_default(),
            verifier: options.verifier,
            // With a draft still in the prompt, a hook does not say whose text was sent.
            prompt_hook_confirms: clears || pending_draft.is_none(),
            interrupting_turn: options.interrupting_turn,
            hooks,
            result: SubmitKeystrokesResult::new(InjectionOutcome::Unconfirmed),
            saw_verifiable: false,
            saw_failure: false,
        };
        let ran = burst.run(commands, clears).await;
        let mut result = SubmitKeystrokesResult {
            discarded_draft: pending_draft.filter(|_| clears),
            ..burst.result
        };
        let session = short(session_id);
        let texts: Vec<_> = commands
            .iter()
            .map(|command| command.text.as_str())
            .collect();
        let (count, all) = (commands.len(), texts.join(" | "));
        match ran {
            Ok(()) => {
                result.outcome = match (burst.saw_failure, burst.saw_verifiable) {
                    (true, _) => InjectionOutcome::Failed,
                    (false, true) => InjectionOutcome::Confirmed,
                    (false, false) => InjectionOutcome::Unconfirmed,
                };
                let outcome = match result.outcome {
                    InjectionOutcome::Failed => "failed",
                    InjectionOutcome::Confirmed => "confirmed",
                    _ => "unconfirmed",
                };
                tracing::info!(
                    "[terminal-submit] {source}: {outcome} - delivered {count} command(s) to session {session}: {all}"
                );
                Ok(result)
            }
            Err(Stop::Held(stage)) => {
                tracing::warn!(
                    "[terminal-submit] {source}: held before {stage} for session {session}: {SESSION_EXITED_REASON}"
                );
                let confirmed = result
                    .deliveries
                    .iter()
                    .filter(|delivery| delivery.confirmed);
                let delivered: HashSet<_> =
                    confirmed.map(|delivery| delivery.text.as_str()).collect();
                let missing = texts.into_iter().filter(|text| !delivered.contains(text));
                let unconfirmed_commands = missing.map(str::to_owned).collect();
                Ok(SubmitKeystrokesResult {
                    outcome: InjectionOutcome::Failed,
                    unconfirmed_commands,
                    held_by: Some(SESSION_EXITED_REASON.to_owned()),
                    deliveries: result.deliveries,
                    ..SubmitKeystrokesResult::new(InjectionOutcome::Failed)
                })
            }
            // Any failure that speaks of an abort counts as one, as in the original.
            Err(Stop::Failed(error)) if error.to_string().contains("abort") => {
                let sent = result.deliveries.iter();
                let pressed = sent
                    .filter(|delivery| delivery.first_sent_at.is_some())
                    .count();
                tracing::info!(
                    "[terminal-submit] {source}: aborted - stopped after {pressed} of {count} command(s) to session {session}: {all}"
                );
                result.outcome = InjectionOutcome::Aborted;
                result.reached_permission_prompt = false;
                Ok(result)
            }
            Err(Stop::Failed(error)) => {
                tracing::error!("[terminal-submit] {source}: keystroke delivery failed: {error}");
                Err(error)
            }
        }
    }

    fn note_typed(&self, session_id: &str, texts: &[&str], origin: TypedOrigin) {
        self.note(
            self.record_typed.as_ref(),
            session_id,
            texts,
            origin,
            |error| {
                self.reporter.report(error, at_stage("typed_text_record"));
                tracing::warn!(
                    "[terminal-submit] could not record typed text for session {}: {}",
                    short(session_id),
                    logged(error)
                );
            },
        );
    }

    fn note_not_delivered(&self, session_id: &str, texts: &[&str], origin: TypedOrigin) {
        let recorder = self.record_not_delivered.as_ref();
        self.note(recorder, session_id, texts, origin, |error| {
            self.reporter
                .report(error, at_stage("typed_text_not_delivered"));
        });
    }

    fn note(
        &self,
        recorder: Option<&TypedTextRecorder>,
        session_id: &str,
        texts: &[&str],
        origin: TypedOrigin,
        failed: impl Fn(&Caught),
    ) {
        let Some(recorder) = recorder.filter(|_| origin == TypedOrigin::Kangentic) else {
            return;
        };
        for text in texts {
            if let Err(error) = recorder(session_id, text) {
                failed(&error);
            }
        }
    }
}

impl SubmitKeystrokesResult {
    fn new(outcome: InjectionOutcome) -> Self {
        Self {
            outcome,
            unconfirmed_commands: Vec::new(),
            deliveries: Vec::new(),
            discarded_draft: None,
            interrupted_turn: false,
            held_by: None,
            reached_permission_prompt: false,
        }
    }
}

/// Why the typing ended early.
enum Stop {
    /// The session exited while the keys were held, before this one.
    Held(&'static str),
    Failed(Caught),
}

impl From<Caught> for Stop {
    fn from(error: Caught) -> Self {
        Self::Failed(error)
    }
}

/// The typing of one list of commands.
struct Burst<'a> {
    main: &'a MainThread,
    sessions: &'a dyn SubmitSessions,
    session_id: &'a str,
    source: &'a str,
    signal: CancellationToken,
    verifier: Option<CommandVerifier>,
    prompt_hook_confirms: bool,
    interrupting_turn: bool,
    hooks: Rc<HookTimes>,
    result: SubmitKeystrokesResult,
    saw_verifiable: bool,
    saw_failure: bool,
}

impl Burst<'_> {
    async fn run(&mut self, commands: &[InjectionCommand], clears: bool) -> Result<(), Stop> {
        self.until_clear("typing").await?;
        if clears {
            self.write(CLEAR_LINE)?;
            self.settle(SETTLE_CAP, SETTLE_IDLE).await?;
        }
        for command in commands {
            self.type_command(command).await?;
            if self.result.reached_permission_prompt {
                self.saw_failure = true;
                tracing::warn!(
                    "[terminal-submit] {}: an Enter reached a permission prompt in session {}; stopping the burst",
                    self.source,
                    short(self.session_id)
                );
                break;
            }
        }
        Ok(())
    }

    async fn type_command(&mut self, command: &InjectionCommand) -> Result<(), Stop> {
        let is_slash_command = command.text.starts_with('/');
        let verifier = self
            .verifier
            .clone()
            .filter(|_| command.verify != InjectionVerifyMode::None);
        self.saw_verifiable |= verifier.is_some();
        self.sessions.mark_system_submit(self.session_id);
        self.write(&command.text)?;
        let idle = if is_slash_command {
            SLASH_PICKER_IDLE
        } else {
            SETTLE_IDLE
        };
        self.settle(SETTLE_CAP, idle).await?;

        let index = self.result.deliveries.len();
        self.result.deliveries.push(CommandDelivery {
            text: command.text.clone(),
            first_sent_at: None,
            confirmed: false,
        });
        let first_sent_at = self.press_enter(index, is_slash_command).await?;
        let Some(verifier) = verifier else {
            self.settle(UNVERIFIED_SETTLE_CAP, SETTLE_IDLE).await?;
            self.note_answered_prompt(first_sent_at);
            return Ok(());
        };

        let check = Check {
            verifier,
            command,
            first_sent_at,
        };
        let mut sent_at = first_sent_at;
        let mut confirmed = false;
        for attempt in 1..=MAX_SUBMIT_ATTEMPTS {
            if attempt > 1 {
                sent_at = self.press_enter(index, false).await?;
            }
            confirmed = self.is_confirmed_within(&check, VERIFY_WINDOW_MS).await?;
            if confirmed {
                break;
            }
            if self.hooks.is_prompt_answered_by(sent_at)
                && !self.hooks.has_prompt_since(first_sent_at)
            {
                self.result.reached_permission_prompt = true;
                break;
            }
        }
        if !confirmed && !self.result.reached_permission_prompt {
            confirmed = self.is_confirmed_within(&check, LAST_GRACE_MS).await?;
        }
        self.result.deliveries[index].confirmed = confirmed;
        if !confirmed {
            self.result.unconfirmed_commands.push(command.text.clone());
            self.saw_failure = true;
            tracing::warn!(
                "[terminal-submit] {}: \"{}\" unconfirmed after {MAX_SUBMIT_ATTEMPTS} attempts plus a {LAST_GRACE_MS}ms grace (first Enter at {})",
                self.source,
                command.text,
                iso_text(first_sent_at)
            );
            self.note_answered_prompt(first_sent_at);
        }
        Ok(())
    }

    /// Presses Enter as soon as the agent can take keys, after an Esc that closes the list of commands. An
    /// Esc comes only once: a second one would empty the prompt. Gives when the Enter was pressed.
    async fn press_enter(
        &mut self,
        index: usize,
        is_first_of_slash_command: bool,
    ) -> Result<f64, Stop> {
        let sends_esc = is_first_of_slash_command && !self.interrupting_turn;
        self.until_clear(if sends_esc { "Esc" } else { "Enter" })
            .await?;
        if sends_esc {
            self.write(ESC)?;
            self.settle(ESC_SETTLE_CAP, SETTLE_IDLE).await?;
            self.until_clear("Enter").await?;
        }
        let sent_at = self.now_ms();
        self.result.deliveries[index]
            .first_sent_at
            .get_or_insert(Number::new(sent_at));
        self.write(ENTER)?;
        self.sessions.drain(self.session_id).await?;
        Ok(sent_at)
    }

    /// Notes that an Enter most likely answered a permission prompt, when the hooks say so.
    fn note_answered_prompt(&mut self, first_sent_at: f64) {
        if self.hooks.is_prompt_answered_by(first_sent_at)
            && !self.hooks.has_prompt_since(first_sent_at)
        {
            self.result.reached_permission_prompt = true;
        }
    }

    async fn is_confirmed_within(&self, check: &Check<'_>, window_ms: f64) -> Result<bool, Caught> {
        let command = check.command;
        let hook_confirmed = || {
            self.prompt_hook_confirms
                && command.verify == InjectionVerifyMode::Submitted
                && self.hooks.has_prompt_since(check.first_sent_at)
        };
        let deadline = self.now_ms() + window_ms;
        while self.now_ms() < deadline {
            if self.signal.is_cancelled() {
                return Err(aborted());
            }
            if hook_confirmed()
                || (check.verifier)(&command.text, check.first_sent_at, command.verify).await?
            {
                return Ok(true);
            }
            self.unless_aborted(self.main.sleep(VERIFY_POLL)).await?;
        }
        Ok(hook_confirmed())
    }

    async fn until_clear(&self, stage: &'static str) -> Result<(), Stop> {
        let clearance = self
            .sessions
            .wait_until_automated_keys_clear(self.session_id, self.source);
        match self.unless_aborted(clearance).await? {
            KeysClearance::Clear => Ok(()),
            KeysClearance::Exited => Err(Stop::Held(stage)),
        }
    }

    /// Waits until what was written has arrived and the agent has drawn it.
    async fn settle(&self, cap: Duration, idle: Duration) -> Result<(), Caught> {
        let _tap = self.sessions.subscribe_data_tap(self.session_id);
        self.sessions.drain(self.session_id).await?;
        let settle = OutputSettle { idle, cap };
        let quiet = self
            .sessions
            .wait_for_output_settle(self.session_id, settle);
        self.unless_aborted(quiet).await
    }

    async fn unless_aborted<T>(&self, wait: impl Future<Output = T>) -> Result<T, Caught> {
        tokio::select! {
            biased;
            () = self.signal.cancelled() => Err(aborted()),
            answer = wait => Ok(answer),
        }
    }

    fn write(&self, data: &str) -> Result<(), Caught> {
        self.sessions.write(self.session_id, data)
    }

    fn now_ms(&self) -> f64 {
        self.main.timers.now_ms()
    }
}

/// What tells whether a command arrived.
struct Check<'a> {
    verifier: CommandVerifier,
    command: &'a InjectionCommand,
    first_sent_at: f64,
}

fn aborted() -> Caught {
    Caught::named("Error", "aborted")
}

/// What the agent's hooks told while commands were typed.
#[derive(Default)]
struct HookTimes {
    prompts: RefCell<Vec<f64>>,
    /// The time each permission hook carries, and when it came.
    permissions: RefCell<Vec<(f64, f64)>>,
}

impl HookTimes {
    fn listener(self: Rc<Self>, session_id: &str, timers: Rc<Timers>) -> EventListener {
        let session_id = session_id.to_owned();
        Rc::new(move |of_session, event| {
            if of_session != session_id {
                return;
            }
            let (at, detail) = (event.ts.get(), event.detail.as_deref());
            if event.r#type == EventType::Prompt {
                // One guessed from the output proves nothing.
                if detail != Some(PromptReason::PtyActivity.as_str()) {
                    self.prompts.borrow_mut().push(at);
                }
            } else if event.r#type == EventType::Idle
                && detail == Some(IdleReason::Permission.as_str())
            {
                self.permissions.borrow_mut().push((at, timers.now_ms()));
            }
        })
    }

    fn has_prompt_since(&self, since: f64) -> bool {
        self.prompts.borrow().iter().any(|at| *at >= since)
    }

    /// Whether a permission prompt was open when this Enter was pressed, and the app heard of it only after.
    fn is_prompt_answered_by(&self, enter_at: f64) -> bool {
        self.permissions.borrow().iter().any(|(at, seen_at)| {
            *seen_at >= enter_at
                && *at <= enter_at + PROMPT_ANSWER_SKEW_MS
                && seen_at - enter_at <= PROMPT_ANSWER_WINDOW_MS
        })
    }
}

/// The commands on one line each. An empty one is left out.
fn normalize_commands(commands: &[InjectionCommand]) -> Vec<InjectionCommand> {
    let on_one_line = commands.iter().map(|command| InjectionCommand {
        text: sanitize_for_pty(&command.text),
        ..command.clone()
    });
    on_one_line
        .filter(|command| !command.text.is_empty())
        .collect()
}

#[cfg(test)]
mod tests;
