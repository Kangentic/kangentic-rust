//! Pastes a message into an agent's terminal and makes sure that it was sent.
//!
//! The text goes in as a bracketed paste, the Enter follows once the agent has drawn it, and then something
//! has to show that the agent took it. When nothing does, the Enter is pressed once more, unless a prompt has
//! opened meanwhile that would take it as its answer.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_analytics::analytics::caught::{Caught, Facts, PasteFacts};
use kangentic_error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_pty_lifecycle::main_thread::MainThread;
use kangentic_pty_lifecycle::terminal_submit::{self, TypedOrigin};
use kangentic_shared_domain::js;
use kangentic_shared_types::{ActivityState, SubmissionContext};
use regex::Regex;
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use super::TypingSessions;
use super::automated_keys::{AutomatedKeys, Clearance};
use super::output_settle::{
    OutputSettled, SettleAborted, SettleOptions, draws_nothing, wait_for_output_settle,
};
use super::slash_command::is_slash_command;
use crate::events::{EventKind, ManagerEvent};

pub use kangentic_pty_lifecycle::terminal_submit::SESSION_EXITED_REASON;

const BRACKETED_PASTE_START: &str = "\x1b[200~";
const BRACKETED_PASTE_END: &str = "\x1b[201~";
const BRACKETED_PASTE_MODE_ON: &str = "\x1b[?2004h";
const BRACKETED_PASTE_MODE_OFF: &str = "\x1b[?2004l";
const ENTER: &str = "\r";

/// In UTF-16 units.
const PASTE_CHUNK_UNITS: usize = 1024;

/// The agent has drawn the paste once its output is quiet for this long.
pub const OUTPUT_SETTLE_IDLE: Duration = Duration::from_millis(250);
/// The Enter comes no sooner than this after the paste.
pub const MIN_GAP: Duration = Duration::from_secs(1);
/// The longest wait for quiet, to which half a millisecond is added for each unit that was pasted.
pub const SETTLE_CAP_MIN: Duration = Duration::from_secs(1);
/// How long the first Enter is given to show that it was taken.
pub const EVIDENCE_FIRST_WAIT: Duration = Duration::from_secs(3);
/// The same for the second.
pub const EVIDENCE_RETRY_WAIT: Duration = Duration::from_secs(2);
const DEFAULT_PASTE_TIMEOUT: Duration = Duration::from_secs(15);
const PASTE_TIMEOUT_MARGIN: Duration = Duration::from_secs(8);
/// Less output than this after an Enter can be a blinking cursor.
pub const POST_ENTER_DATA_FLOOR_UNITS: usize = 50;

/// Whether the agent took a message. An agent that cannot tell has none.
pub type SubmissionVerifier =
    Rc<dyn Fn(SubmissionContext) -> LocalBoxFuture<'static, Result<bool, Caught>>>;

pub struct PasteOptions {
    /// Whether the text is marked as a paste.
    pub bracketed: bool,
    /// For everything after the first wait for clear keys. Without it, by the length of the text.
    pub timeout: Option<Duration>,
    pub signal: Option<CancellationToken>,
    /// Who asks, for the log.
    pub source: Option<String>,
    pub verifier: Option<SubmissionVerifier>,
    /// Whether output after the Enter counts as proof.
    pub allow_any_data_fallback: bool,
    pub retry_enter: bool,
    /// Nobody is at the keyboard, so nothing is typed while a prompt is open.
    pub automated: bool,
    /// How long to wait for that before anything is typed. Without it, for as long as it takes.
    pub clearance_timeout: Option<Duration>,
    /// Pasted ahead of the text, each on its own.
    pub leading_packets: Vec<String>,
    /// Called once, when the first Enter has reached the terminal.
    pub on_entered: Option<Box<dyn FnOnce()>>,
    /// The text is a slash command of a person. An id in it can become the agent's own, as in `/resume <id>`, so it is
    /// not passed over when the output is read.
    pub person_command: bool,
}

impl Default for PasteOptions {
    fn default() -> Self {
        Self {
            bracketed: true,
            timeout: None,
            signal: None,
            source: None,
            verifier: None,
            allow_any_data_fallback: true,
            retry_enter: true,
            automated: false,
            clearance_timeout: None,
            leading_packets: Vec::new(),
            on_entered: None,
            person_command: false,
        }
    }
}

/// The options of a paste with no Enter.
#[derive(Debug, Clone)]
pub struct PasteOnlyOptions {
    pub bracketed: bool,
    pub signal: Option<CancellationToken>,
    pub source: Option<String>,
    pub timeout: Option<Duration>,
}

impl Default for PasteOnlyOptions {
    fn default() -> Self {
        Self {
            bracketed: true,
            signal: None,
            source: None,
            timeout: None,
        }
    }
}

/// How much output there was, for a report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PasteOutputBucket {
    #[serde(rename = "0")]
    None,
    #[serde(rename = "1-9")]
    Under10,
    #[serde(rename = "10-49")]
    Under50,
    #[serde(rename = "50+")]
    Enough,
}

impl PasteOutputBucket {
    #[must_use]
    pub const fn of(units: usize) -> Self {
        match units {
            0 => Self::None,
            1..10 => Self::Under10,
            10..POST_ENTER_DATA_FLOOR_UNITS => Self::Under50,
            _ => Self::Enough,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "0",
            Self::Under10 => "1-9",
            Self::Under50 => "10-49",
            Self::Enough => "50+",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PasteFailureReason {
    PasteModeOff,
    NoSignal,
}

/// What a paste that showed no sign of being taken saw.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PasteFailureFacts {
    pub reason: PasteFailureReason,
    pub retried: bool,
    pub first_window_takes_data: bool,
    pub paste_mode_off: bool,
    pub settle_output: bool,
    pub first_window_bytes: PasteOutputBucket,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_window_bytes: Option<PasteOutputBucket>,
}

/// What the keys were held before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PasteHeldStage {
    Writing,
    Enter,
    RetryEnter,
}

impl PasteHeldStage {
    const fn label(self) -> &'static str {
        match self {
            Self::Writing => "writing",
            Self::Enter => "Enter",
            Self::RetryEnter => "the retry Enter",
        }
    }
}

/// Why a paste failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasteFailure {
    /// `before_write` says that nothing was typed for certain.
    Aborted {
        before_write: bool,
    },
    Timeout,
    NoSubmissionEvidence(PasteFailureFacts),
    Held {
        reason: String,
        stage: PasteHeldStage,
    },
}

impl PasteFailure {
    /// `error.code`
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Aborted { .. } => "aborted",
            Self::Timeout => "timeout",
            Self::NoSubmissionEvidence(_) => "no-submission-evidence",
            Self::Held { .. } => "held",
        }
    }

    /// `pasteFailureDetail`: the failure in a sentence for the user.
    #[must_use]
    pub fn detail(&self) -> String {
        match self {
            Self::NoSubmissionEvidence(facts) => match facts.reason {
                PasteFailureReason::PasteModeOff => {
                    "The message was pasted while the agent had a prompt or dialog open, so Enter was not pressed again."
                }
                PasteFailureReason::NoSignal => {
                    "The message was pasted, but the agent showed no sign of taking it."
                }
            }
            .to_owned(),
            Self::Timeout => "The paste did not finish in time.".to_owned(),
            Self::Aborted { .. } => "The paste was stopped before it finished.".to_owned(),
            Self::Held { reason, stage } => match stage {
                PasteHeldStage::Enter => format!("The message was pasted, but Enter was not pressed: {reason}."),
                PasteHeldStage::RetryEnter => format!(
                    "The message was pasted and Enter was pressed, but the agent showed no sign of taking it and Enter was not pressed again: {reason}."
                ),
                PasteHeldStage::Writing => format!("The message was not pasted: {reason}."),
            },
        }
    }
}

/// A paste that failed, with the text the log and a report get.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct PasteSubmitError {
    pub failure: PasteFailure,
    message: String,
}

impl PasteSubmitError {
    pub const NAME: &'static str = "PasteSubmitError";

    fn aborted(message: &str) -> Self {
        Self {
            failure: PasteFailure::Aborted {
                before_write: false,
            },
            message: format!("paste-engine: {message}"),
        }
    }

    fn held(source: &str, stage: PasteHeldStage, reason: &str) -> Self {
        Self {
            failure: PasteFailure::Held {
                reason: reason.to_owned(),
                stage,
            },
            message: format!(
                "paste-engine: {source} held before {}: {reason}",
                stage.label()
            ),
        }
    }

    fn timeout(source: &str, limit: Duration) -> Self {
        Self {
            failure: PasteFailure::Timeout,
            message: format!("paste-engine: {source} exceeded {}ms", limit.as_millis()),
        }
    }
}

/// What the paste engine fails with.
#[derive(Debug, Clone, thiserror::Error)]
pub enum PasteError {
    #[error(transparent)]
    Submit(#[from] PasteSubmitError),
    /// The agent's own check failed.
    #[error(transparent)]
    Verifier(Caught),
}

impl PasteError {
    /// `userFacingDetailOf`
    #[must_use]
    pub fn user_facing_detail(&self) -> Option<String> {
        match self {
            Self::Submit(error) => Some(error.failure.detail()),
            Self::Verifier(_) => None,
        }
    }
}

/// The failure as a report reads it.
impl From<PasteError> for Caught {
    fn from(error: PasteError) -> Self {
        let error = match error {
            PasteError::Verifier(caught) => return caught,
            PasteError::Submit(error) => error,
        };
        let paste = match &error.failure {
            PasteFailure::NoSubmissionEvidence(facts) => Some(PasteFacts {
                reason: Some(
                    match facts.reason {
                        PasteFailureReason::PasteModeOff => "paste-mode-off",
                        PasteFailureReason::NoSignal => "no-signal",
                    }
                    .to_owned(),
                ),
                first_window_takes_data: Some(facts.first_window_takes_data),
                retried: Some(facts.retried),
                paste_mode_off: Some(facts.paste_mode_off),
                settle_output: Some(facts.settle_output),
                first_window_bytes: Some(facts.first_window_bytes.as_str().to_owned()),
                retry_window_bytes: facts
                    .retry_window_bytes
                    .map(|bucket| bucket.as_str().to_owned()),
            }),
            _ => None,
        };
        Self::new(
            Facts {
                error: CaughtError {
                    name: Some(PasteSubmitError::NAME.to_owned()),
                    message: error.message,
                    code: Some(ErrorCode::Text(error.failure.code().to_owned())),
                    ..CaughtError::default()
                },
                paste,
                ..Facts::default()
            },
            None,
        )
    }
}

fn settle_cap(units: usize) -> Duration {
    // `Math.round(units * 0.5)`
    SETTLE_CAP_MIN + Duration::from_millis(units.div_ceil(2) as u64)
}

/// The longest the wait for a text the agent shows for a long paste takes.
fn settle_limit(units: usize) -> Duration {
    2 * settle_cap(units)
}

fn default_timeout(units: usize) -> Duration {
    DEFAULT_PASTE_TIMEOUT.max(settle_limit(units) + PASTE_TIMEOUT_MARGIN)
}

/// Takes out what a terminal would act on: every control character but the tab and the line feed.
#[must_use]
pub fn sanitize_for_paste(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|character| !matches!(character, '\0'..='\x08' | '\x0b'..='\x1f'))
        .collect()
}

fn wire_packets<'a>(packets: impl IntoIterator<Item = &'a str>, bracketed: bool) -> Vec<String> {
    packets
        .into_iter()
        .map(|packet| {
            let safe = sanitize_for_paste(packet);
            if bracketed {
                format!("{BRACKETED_PASTE_START}{safe}{BRACKETED_PASTE_END}")
            } else {
                safe
            }
        })
        .collect()
}

/// The packet in pieces of at most 1,024 UTF-16 units. An emoji, which has two, is never cut.
fn chunks(packet: &str) -> Vec<&str> {
    let mut pieces = Vec::new();
    let (mut start, mut units) = (0, 0);
    for (index, character) in packet.char_indices() {
        if units + character.len_utf16() > PASTE_CHUNK_UNITS {
            pieces.push(&packet[start..index]);
            (start, units) = (index, 0);
        }
        units += character.len_utf16();
    }
    if start < packet.len() {
        pieces.push(&packet[start..]);
    }
    pieces
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Evidence {
    Verifier,
    Activity,
    Data,
    FirstWindowData,
    Exited,
    Timeout,
}

impl fmt::Display for Evidence {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Verifier => "verifier",
            Self::Activity => "activity",
            Self::Data => "data",
            Self::FirstWindowData => "first-window-data",
            Self::Exited => "exited",
            Self::Timeout => "timeout",
        })
    }
}

/// How one Enter is judged.
struct EvidenceWindow<'a> {
    timeout: Duration,
    verifier: Option<&'a SubmissionVerifier>,
    entered_at: f64,
    takes_data: bool,
    /// The output since the Enter, in UTF-16 units.
    output: &'a Rc<Cell<usize>>,
}

/// The time a paste is given, and the caller's own signal, as one.
struct Limit {
    main: MainThread,
    /// Cancelled by either.
    signal: CancellationToken,
    callers: Option<CancellationToken>,
    is_timed_out: Rc<Cell<bool>>,
    timer: kangentic_activity_tracking::TimerId,
}

impl Limit {
    fn start(main: &MainThread, limit: Duration, callers: Option<CancellationToken>) -> Self {
        let signal = callers
            .as_ref()
            .map_or_else(CancellationToken::new, CancellationToken::child_token);
        let is_timed_out = Rc::new(Cell::new(false));
        let (timed_out, to_cancel) = (is_timed_out.clone(), signal.clone());
        let timer = main.timers.after(limit, move || {
            timed_out.set(true);
            to_cancel.cancel();
        });
        Self {
            main: main.clone(),
            signal,
            callers,
            is_timed_out,
            timer,
        }
    }

    /// The time ran out, and the caller did not give up.
    fn is_overrun(&self) -> bool {
        self.is_timed_out.get()
            && !self
                .callers
                .as_ref()
                .is_some_and(CancellationToken::is_cancelled)
    }
}

impl Drop for Limit {
    fn drop(&mut self) {
        self.main.timers.clear(self.timer);
    }
}

/// `createPasteEngine(sessionManager)`
#[derive(Clone)]
pub struct PasteEngine {
    pub main: MainThread,
    pub sessions: Rc<dyn TypingSessions>,
    pub keys: Rc<AutomatedKeys>,
}

impl terminal_submit::PasteEngine for PasteEngine {
    type SubmitOptions = PasteOptions;
    type PasteOptions = PasteOnlyOptions;
    type Error = PasteError;

    fn paste_and_submit<'a>(
        &'a self,
        session_id: &'a str,
        text: &'a str,
        origin: TypedOrigin,
        mut options: PasteOptions,
    ) -> LocalBoxFuture<'a, Result<(), PasteError>> {
        options.person_command = origin == TypedOrigin::Person && is_slash_command(text);
        Box::pin(self.submit(session_id, text, options))
    }

    fn paste<'a>(
        &'a self,
        session_id: &'a str,
        packets: &'a [String],
        options: PasteOnlyOptions,
    ) -> LocalBoxFuture<'a, Result<(), PasteError>> {
        Box::pin(async move { Ok(self.paste_packets(session_id, packets, options).await?) })
    }
}

/// One message on its way into a session.
struct Submission<'a> {
    engine: &'a PasteEngine,
    session_id: &'a str,
    source: &'a str,
    is_automated: bool,
}

impl Submission<'_> {
    /// Waits until the app may type. A paste of the user's own never waits.
    async fn clearance(
        &self,
        stage: PasteHeldStage,
        signal: Option<&CancellationToken>,
        timeout: Option<Duration>,
    ) -> Result<(), PasteSubmitError> {
        if !self.is_automated {
            return Ok(());
        }
        let PasteEngine {
            main,
            sessions,
            keys,
        } = self.engine;
        let (session_id, source) = (self.session_id, self.source);
        let aborted = || PasteSubmitError {
            failure: PasteFailure::Aborted {
                before_write: stage == PasteHeldStage::Writing,
            },
            message: format!(
                "paste-engine: {source} aborted while the session could not take keys"
            ),
        };
        let signal = signal.cloned();
        let cleared = match timeout {
            Some(timeout) => {
                keys.wait_for_clearance(main, sessions, session_id, source, signal, timeout)
                    .await
            }
            None => {
                let (main, sessions) = (main.clone(), sessions.clone());
                let (session_id, source) = (session_id.to_owned(), source.to_owned());
                keys.clone()
                    .wait_until_clear(main, sessions, session_id, source, signal)
                    .await
            }
        };
        let held = |reason: &str| Err(PasteSubmitError::held(source, stage, reason));
        match cleared {
            Clearance::Clear => Ok(()),
            Clearance::Aborted => Err(aborted()),
            Clearance::Exited => held(SESSION_EXITED_REASON),
            Clearance::Timeout => match keys.hold_reason(&**sessions, session_id) {
                Some(reason) => held(&reason),
                None => held("the session could not take keys in time"),
            },
        }
    }
}

/// Follows the modes the agent sets, and whether it ended, while a message is on its way.
struct Watch {
    is_paste_mode_off: Rc<Cell<bool>>,
    is_exited: Rc<Cell<bool>>,
    _listening: [crate::events::Subscription; 2],
    _tap: Box<dyn std::any::Any>,
}

impl Watch {
    fn start(sessions: &dyn TypingSessions, session_id: &str) -> Self {
        let tap = sessions.subscribe_data_tap(session_id);
        let is_paste_mode_off = Rc::new(Cell::new(false));
        let is_exited = Rc::new(Cell::new(false));
        let (mode, id) = (is_paste_mode_off.clone(), session_id.to_owned());
        let modes = sessions.events().on(EventKind::DataTap, move |event| {
            let ManagerEvent::DataTap {
                session_id, data, ..
            } = event
            else {
                return;
            };
            if *session_id != id {
                return;
            }
            // The last one of a chunk counts.
            let (off, on) = (
                data.rfind(BRACKETED_PASTE_MODE_OFF),
                data.rfind(BRACKETED_PASTE_MODE_ON),
            );
            if off != on {
                mode.set(off > on);
            }
        });
        let (exited, id) = (is_exited.clone(), session_id.to_owned());
        let exits = sessions.events().on(EventKind::Exit, move |event| {
            if matches!(event, ManagerEvent::Exit { session_id, .. } if *session_id == id) {
                exited.set(true);
            }
        });
        Self {
            is_paste_mode_off,
            is_exited,
            _listening: [modes, exits],
            _tap: tap,
        }
    }
}

impl PasteEngine {
    /// Pastes the text, presses Enter, and waits for a sign that the agent took it.
    ///
    /// # Errors
    /// When the paste was given up, took too long, was held for good, or showed no sign of being taken.
    pub async fn submit(
        &self,
        session_id: &str,
        text: &str,
        mut options: PasteOptions,
    ) -> Result<(), PasteError> {
        let start = self.main.timers.now_ms();
        let safe_text = sanitize_for_paste(text);
        let leading = options.leading_packets.iter().map(String::as_str);
        // With something ahead of it, an empty text gets no packet of its own.
        let own = (leading.len() == 0 || !safe_text.is_empty()).then_some(text);
        let packets = wire_packets(leading.chain(own), options.bracketed);
        let units = packets.iter().map(|packet| js::length(packet)).sum();
        let limit = options.timeout.unwrap_or_else(|| default_timeout(units));
        let source = options
            .source
            .take()
            .unwrap_or_else(|| "unknown".to_owned());
        let submission = Submission {
            engine: self,
            session_id,
            source: &source,
            is_automated: options.automated,
        };
        submission
            .clearance(
                PasteHeldStage::Writing,
                options.signal.as_ref(),
                options.clearance_timeout,
            )
            .await?;
        let time = Limit::start(&self.main, limit, options.signal.take());
        let watch = Watch::start(&*self.sessions, session_id);
        let submitted = self
            .submit_in_time(
                &submission,
                &safe_text,
                &packets,
                units,
                options,
                &time,
                &watch,
                start,
            )
            .await;
        match submitted {
            Err(_) if time.is_overrun() => Err(PasteSubmitError::timeout(&source, limit).into()),
            submitted => submitted,
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the first half worked them out, once"
    )]
    async fn submit_in_time(
        &self,
        submission: &Submission<'_>,
        safe_text: &str,
        packets: &[String],
        units: usize,
        options: PasteOptions,
        time: &Limit,
        watch: &Watch,
        start: f64,
    ) -> Result<(), PasteError> {
        let (session_id, source) = (submission.session_id, submission.source);
        let (sessions, signal) = (&self.sessions, &time.signal);
        let now = || self.main.timers.now_ms();
        let held = |stage| PasteSubmitError::held(source, stage, SESSION_EXITED_REASON);
        // Bounded by the time of the whole paste.
        let clearance_limit = Some(options.timeout.unwrap_or_else(|| default_timeout(units)));

        sessions.drain(session_id).await;
        if signal.is_cancelled() {
            return Err(PasteSubmitError {
                failure: PasteFailure::Aborted { before_write: true },
                message: "paste-engine: aborted before write".to_owned(),
            }
            .into());
        }
        let write_start = now();
        if !options.person_command {
            sessions.note_sent_text(session_id, &packets.concat());
        }
        self.write_packets(session_id, packets, signal).await?;
        let write_ms = now() - write_start;

        let settle_start = now();
        let shown_as = sessions.paste_shown_as(session_id, js::length(safe_text));
        let settled = self.settle(session_id, units, signal, shown_as).await?;
        let settle_ms = now() - settle_start;
        if watch.is_exited.get() {
            return Err(held(PasteHeldStage::Enter).into());
        }
        submission
            .clearance(PasteHeldStage::Enter, Some(signal), clearance_limit)
            .await?;
        if watch.is_exited.get() {
            return Err(held(PasteHeldStage::Enter).into());
        }

        let entered_at = now();
        sessions.write(session_id, ENTER);
        sessions.drain(session_id).await;
        if let Some(on_entered) = options.on_entered {
            on_entered();
        }
        let evidence_start = now();
        // While a hook will tell of the turn, a redraw proves nothing. A command can run with no turn.
        let first_window_takes_data = options.allow_any_data_fallback
            && (is_slash_command(safe_text) || !sessions.expects_turn_after_submit(session_id));
        let first_output = Rc::new(Cell::new(0));
        let retry_output = Rc::new(Cell::new(0));
        let mut evidence = if watch.is_exited.get() {
            Evidence::Exited
        } else {
            let window = EvidenceWindow {
                timeout: EVIDENCE_FIRST_WAIT,
                verifier: options.verifier.as_ref(),
                entered_at,
                takes_data: first_window_takes_data,
                output: &first_output,
            };
            self.wait_for_evidence(session_id, signal, window).await?
        };
        let mut retried = false;
        let facts = |reason, retried, retry_window_bytes| {
            PasteFailure::NoSubmissionEvidence(PasteFailureFacts {
                reason,
                retried,
                first_window_takes_data,
                paste_mode_off: watch.is_paste_mode_off.get(),
                settle_output: settled.observed_output,
                first_window_bytes: PasteOutputBucket::of(first_output.get()),
                retry_window_bytes,
            })
        };
        if evidence == Evidence::Timeout && options.retry_enter {
            if watch.is_paste_mode_off.get() {
                return Err(PasteSubmitError {
                    failure: facts(PasteFailureReason::PasteModeOff, false, None),
                    message: format!(
                        "paste-engine: {source} sent paste but agent disabled bracketed-paste mode (modal/prompt focused). Skipped retry to avoid confirming a destructive action."
                    ),
                }
                .into());
            }
            submission
                .clearance(PasteHeldStage::RetryEnter, Some(signal), clearance_limit)
                .await?;
            if watch.is_exited.get() {
                return Err(held(PasteHeldStage::RetryEnter).into());
            }
            retried = true;
            let entered_at = now();
            sessions.write(session_id, ENTER);
            sessions.drain(session_id).await;
            let window = EvidenceWindow {
                timeout: EVIDENCE_RETRY_WAIT,
                verifier: options.verifier.as_ref(),
                entered_at,
                takes_data: options.allow_any_data_fallback,
                output: &retry_output,
            };
            evidence = self.wait_for_evidence(session_id, signal, window).await?;
            if matches!(evidence, Evidence::Timeout | Evidence::Exited)
                && options.allow_any_data_fallback
                && first_output.get() >= POST_ENTER_DATA_FLOOR_UNITS
            {
                evidence = Evidence::FirstWindowData;
            }
        }
        if evidence == Evidence::Exited {
            return Err(held(PasteHeldStage::RetryEnter).into());
        }
        let evidence_ms = now() - evidence_start;
        if evidence == Evidence::Timeout {
            let retry_window_bytes = retried.then(|| PasteOutputBucket::of(retry_output.get()));
            let retry = if retried { " (1 retry)" } else { "" };
            return Err(PasteSubmitError {
                failure: facts(PasteFailureReason::NoSignal, retried, retry_window_bytes),
                message: format!(
                    "paste-engine: {source} sent paste + \\r{retry} but agent emitted no signal in {evidence_ms}ms"
                ),
            }
            .into());
        }
        let total_ms = now() - start;
        let chunks = units.div_ceil(PASTE_CHUNK_UNITS);
        let retry = if retried { " (after 1 retry)" } else { "" };
        let (reason, output) = (settled.reason.as_str(), settled.observed_output);
        tracing::info!(
            "[paste-engine] {source}: {units}b in {chunks} chunks ({write_ms}ms) + settle {settle_ms}ms ({reason}, output={output}) + evidence={evidence}{retry} {evidence_ms}ms = {total_ms}ms total"
        );
        Ok(())
    }

    /// Pastes each packet on its own and presses no Enter.
    ///
    /// # Errors
    /// When the paste was given up or took too long.
    pub async fn paste_packets(
        &self,
        session_id: &str,
        raw_packets: &[String],
        options: PasteOnlyOptions,
    ) -> Result<(), PasteSubmitError> {
        if raw_packets.is_empty() {
            return Ok(());
        }
        let start = self.main.timers.now_ms();
        let packets = wire_packets(raw_packets.iter().map(String::as_str), options.bracketed);
        let units = packets.iter().map(|packet| js::length(packet)).sum();
        let limit = options.timeout.unwrap_or_else(|| default_timeout(units));
        let source = options.source.as_deref().unwrap_or("unknown");
        let time = Limit::start(&self.main, limit, options.signal);
        let _tap = self.sessions.subscribe_data_tap(session_id);
        let pasted = async {
            self.sessions.drain(session_id).await;
            if time.signal.is_cancelled() {
                return Err(PasteSubmitError::aborted("aborted before write"));
            }
            self.sessions.note_sent_text(session_id, &packets.concat());
            self.write_packets(session_id, &packets, &time.signal)
                .await?;
            self.settle(session_id, units, &time.signal, None).await
        };
        let settled = match pasted.await {
            Err(_) if time.is_overrun() => return Err(PasteSubmitError::timeout(source, limit)),
            pasted => pasted?,
        };
        let total_ms = self.main.timers.now_ms() - start;
        let (count, reason, output) = (
            packets.len(),
            settled.reason.as_str(),
            settled.observed_output,
        );
        tracing::info!(
            "[paste-engine] {source}: pasted {count} packet(s), {units}b, no Enter + settle ({reason}, output={output}) = {total_ms}ms total"
        );
        Ok(())
    }

    /// Writes the chunks, and lets the rest of the app go on between any two.
    async fn write_packets(
        &self,
        session_id: &str,
        packets: &[String],
        signal: &CancellationToken,
    ) -> Result<(), PasteSubmitError> {
        for (index, packet) in packets.iter().enumerate() {
            if index > 0 {
                tokio::task::yield_now().await;
            }
            if signal.is_cancelled() {
                return Err(PasteSubmitError::aborted("aborted between packets"));
            }
            for (index, chunk) in chunks(packet).iter().enumerate() {
                if index > 0 {
                    tokio::task::yield_now().await;
                }
                if signal.is_cancelled() {
                    return Err(PasteSubmitError::aborted("aborted during chunked write"));
                }
                self.sessions.write_raw(session_id, chunk);
            }
        }
        Ok(())
    }

    async fn settle(
        &self,
        session_id: &str,
        units: usize,
        signal: &CancellationToken,
        shown_as: Option<Regex>,
    ) -> Result<OutputSettled, PasteSubmitError> {
        let options = SettleOptions {
            idle: OUTPUT_SETTLE_IDLE,
            cap: if shown_as.is_some() {
                settle_limit(units)
            } else {
                settle_cap(units)
            },
            until: shown_as,
            floor: MIN_GAP,
        };
        wait_for_output_settle(
            &self.main.timers,
            &*self.sessions,
            session_id,
            options,
            signal,
        )
        .await
        .map_err(|stage| {
            PasteSubmitError::aborted(match stage {
                SettleAborted::Before => "aborted before settle",
                SettleAborted::Floor => "aborted during minimum-gap floor",
                SettleAborted::During => "aborted during output settle",
            })
        })
    }

    /// Waits for the first sign that the agent took the Enter.
    async fn wait_for_evidence(
        &self,
        session_id: &str,
        signal: &CancellationToken,
        window: EvidenceWindow<'_>,
    ) -> Result<Evidence, PasteError> {
        if signal.is_cancelled() {
            return Err(PasteSubmitError::aborted("aborted before evidence wait").into());
        }
        let (answer, answered) = oneshot::channel();
        let answer = Rc::new(Cell::new(Some(answer)));
        // Nothing is counted once there is an answer, though the wait takes notice of it only at its next turn.
        let is_over = Rc::new(Cell::new(false));
        let finish = {
            let (signal, is_over) = (signal.clone(), is_over.clone());
            move |evidence| {
                is_over.set(true);
                if !signal.is_cancelled()
                    && let Some(answer) = answer.take()
                {
                    // Nobody waits any more when this fails.
                    let _ = answer.send(evidence);
                }
            }
        };
        let listen = |kind| {
            let (finish, id, timers) = (
                finish.clone(),
                session_id.to_owned(),
                self.main.timers.clone(),
            );
            let (output, takes_data, entered_at) =
                (window.output.clone(), window.takes_data, window.entered_at);
            let is_over = is_over.clone();
            self.sessions.events().on(kind, move |event| match event {
                ManagerEvent::DataTap {
                    session_id, data, ..
                } if *session_id == id => {
                    if is_over.get() || timers.now_ms() < entered_at || draws_nothing(data) {
                        return;
                    }
                    output.set(output.get() + js::length(data));
                    if takes_data && output.get() >= POST_ENTER_DATA_FLOOR_UNITS {
                        finish(Evidence::Data);
                    }
                }
                ManagerEvent::Activity {
                    session_id,
                    activity: ActivityState::Thinking,
                    ..
                } if *session_id == id => finish(Evidence::Activity),
                ManagerEvent::Exit { session_id, .. } if *session_id == id => {
                    finish(Evidence::Exited)
                }
                _ => {}
            })
        };
        let _listening = [EventKind::DataTap, EventKind::Activity, EventKind::Exit].map(listen);
        let timer = self.main.timers.after(window.timeout, {
            let finish = finish.clone();
            move || finish(Evidence::Timeout)
        });
        let verified = async {
            match window.verifier {
                Some(verifier) => match verifier(SubmissionContext::Paste).await {
                    Ok(true) => Ok(Evidence::Verifier),
                    Ok(false) => std::future::pending().await,
                    Err(caught) => Err(PasteError::Verifier(caught)),
                },
                None => std::future::pending().await,
            }
        };
        let evidence = tokio::select! {
            biased;
            Ok(evidence) = answered => Ok(evidence),
            () = signal.cancelled() => {
                Err(PasteSubmitError::aborted("aborted during evidence wait").into())
            }
            verified = verified => verified,
        };
        self.main.timers.clear(timer);
        evidence
    }
}

#[cfg(test)]
mod report_tests {
    use kangentic_analytics::analytics::caught::Caught;

    use super::*;

    #[test]
    fn a_report_of_a_failed_paste_says_why_in_fixed_words() {
        let facts = |reason| PasteFailureFacts {
            reason,
            retried: true,
            first_window_takes_data: false,
            paste_mode_off: true,
            settle_output: false,
            first_window_bytes: PasteOutputBucket::of(9),
            retry_window_bytes: Some(PasteOutputBucket::of(10)),
        };
        for (reason, word) in [
            (PasteFailureReason::PasteModeOff, "paste-mode-off"),
            (PasteFailureReason::NoSignal, "no-signal"),
        ] {
            let caught = Caught::from(PasteError::Submit(PasteSubmitError {
                failure: PasteFailure::NoSubmissionEvidence(facts(reason)),
                message: "paste-engine: test".to_owned(),
            }));
            let paste = format!("{caught:?}");
            for said in [word, "\"1-9\"", "\"10-49\"", "no-submission-evidence"] {
                assert!(paste.contains(said), "{said}: {paste}");
            }
        }
        assert_eq!(PasteOutputBucket::of(0).as_str(), "0");
        assert_eq!(PasteOutputBucket::of(5_000).as_str(), "50+");

        // A paste that was held carries no facts of a paste, and the agent's own failure stays as it is.
        let held = Caught::from(PasteError::Submit(PasteSubmitError::held(
            "test",
            PasteHeldStage::Enter,
            SESSION_EXITED_REASON,
        )));
        assert!(!format!("{held:?}").contains("no-signal"));
        let own = Caught::named("VerifierError", "the agent's check failed");
        let kept = Caught::from(PasteError::Verifier(own));
        assert_eq!(kept.error().name.as_deref(), Some("VerifierError"));
        assert_eq!(kept.error().message, "the agent's check failed");
    }

    /// Better than the original, where the agent gets two question marks for an emoji at such a place.
    #[test]
    fn a_long_paste_is_cut_beside_an_emoji_and_never_in_it() {
        let lengths = |text: &str| {
            let pieces = chunks(text);
            assert_eq!(pieces.concat(), text);
            let units = pieces.iter().map(|piece| piece.encode_utf16().count());
            units.collect::<Vec<_>>()
        };
        let most = PASTE_CHUNK_UNITS;
        assert_eq!(lengths(""), [0; 0]);
        assert_eq!(lengths(&"x".repeat(most)), [most]);
        assert_eq!(lengths(&"x".repeat(most * 2 + 1)), [most, most, 1]);
        let before = "x".repeat(most - 1);
        assert_eq!(lengths(&format!("{before}😀y")), [most - 1, 3]);
        assert_eq!(lengths(&format!("{}😀y", &before[1..])), [most, 1]);
    }

    #[test]
    fn the_log_says_that_a_paste_lost_its_terminal_or_ran_out_of_time() {
        assert_eq!(Evidence::Exited.to_string(), "exited");
        assert_eq!(Evidence::Timeout.to_string(), "timeout");
    }

    #[test]
    fn a_paste_is_bracketed_and_names_no_limit_of_its_own_unless_asked_otherwise() {
        let options = PasteOnlyOptions::default();
        assert!(options.bracketed);
        assert!(options.signal.is_none() && options.source.is_none() && options.timeout.is_none());
    }
}
