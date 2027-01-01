//! `transcription.ts`: dictation, for the windows that ask for it.
//!
//! A window starts a session, sends it sound, and hears its text. The text goes to a terminal or into a field.

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_automations::turn_end::turn_app::{PasteOptions, TerminalPaste};
use kangentic_pty_host::protocol::WriteOrigin;
use kangentic_pty_sessions::manager::SessionManager;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    DictationAudioChunk, DictationConfig, DictationInfo, DictationMicPermission,
    DictationModelProgress, DictationStartOptions, DictationStartOutcome, DictationStartResult,
    Number,
};
use kangentic_transcription::owners::{DictationSessions, DictationWindow, SessionOwners};
use kangentic_transcription::service::{ServiceEvent, TranscriptionService};
use serde_json::Value;

use crate::app::{Background, Failure};

/// `transcriptionService`, as the messages use it.
pub trait Transcriber: DictationSessions {
    fn listen(&self, listener: Box<dyn Fn(ServiceEvent) + Send + Sync>);

    fn start(
        &self,
        options: DictationStartOptions,
    ) -> LocalBoxFuture<'_, Result<DictationStartResult, Failure>>;

    /// The text to keep.
    fn finalize<'a>(
        &'a self,
        dictation_session_id: &'a str,
        expected_frames: Option<u64>,
    ) -> LocalBoxFuture<'a, Result<String, Failure>>;

    fn info<'a>(&'a self, config: &'a DictationConfig) -> LocalBoxFuture<'a, DictationInfo>;

    fn download_model<'a>(
        &'a self,
        config: &'a DictationConfig,
    ) -> LocalBoxFuture<'a, Result<(), Failure>>;

    /// `None` once dictation is off.
    fn prewarm(&self, config: Option<DictationConfig>) -> LocalBoxFuture<'static, ()>;

    fn ingest(&self, dictation_session_id: &str, pcm: Vec<i16>);
}

impl Transcriber for TranscriptionService {
    fn listen(&self, listener: Box<dyn Fn(ServiceEvent) + Send + Sync>) {
        Self::listen(self, listener);
    }

    fn start(
        &self,
        options: DictationStartOptions,
    ) -> LocalBoxFuture<'_, Result<DictationStartResult, Failure>> {
        Box::pin(async move { Ok(Self::start(self, options).await?) })
    }

    fn finalize<'a>(
        &'a self,
        dictation_session_id: &'a str,
        expected_frames: Option<u64>,
    ) -> LocalBoxFuture<'a, Result<String, Failure>> {
        Box::pin(
            async move { Ok(Self::finalize(self, dictation_session_id, expected_frames).await?) },
        )
    }

    fn info<'a>(&'a self, config: &'a DictationConfig) -> LocalBoxFuture<'a, DictationInfo> {
        Box::pin(Self::info(self, config))
    }

    fn download_model<'a>(
        &'a self,
        config: &'a DictationConfig,
    ) -> LocalBoxFuture<'a, Result<(), Failure>> {
        Box::pin(async move { Ok(Self::download_model(self, config).await?) })
    }

    fn prewarm(&self, config: Option<DictationConfig>) -> LocalBoxFuture<'static, ()> {
        Box::pin(Self::prewarm(self, config))
    }

    fn ingest(&self, dictation_session_id: &str, pcm: Vec<i16>) {
        Self::ingest(self, dictation_session_id, pcm);
    }
}

/// `systemPreferences`, for the microphone on macOS.
pub trait MicrophoneAccess {
    /// `getMediaAccessStatus('microphone')`
    fn status(&self) -> String;

    /// `askForMediaAccess('microphone')`: asks the user.
    fn ask(&self) -> LocalBoxFuture<'static, Result<bool, Failure>>;
}

/// What dictated text is typed into.
pub trait DictatedInput {
    /// `write(sessionId, data, 'user')`
    fn write(&self, session_id: &str, data: &str);

    /// `getPromptEndKeys`: what brings the cursor to the end of the prompt.
    fn prompt_end_keys(&self, session_id: &str) -> String;
}

impl DictatedInput for SessionManager {
    fn write(&self, session_id: &str, data: &str) {
        Self::write(self, session_id, data, WriteOrigin::User);
    }

    fn prompt_end_keys(&self, session_id: &str) -> String {
        Self::prompt_end_keys(self, session_id)
    }
}

/// What the window that started a session hears of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DictationText {
    /// `IPC.TRANSCRIBE_PARTIAL`
    Partial {
        dictation_session_id: String,
        text: String,
    },
    /// `IPC.TRANSCRIBE_FINAL`
    Final {
        dictation_session_id: String,
        text: String,
    },
}

#[derive(Debug, thiserror::Error)]
enum BadValue {
    #[error("byte length of Int16Array should be a multiple of 2")]
    HalfSample,
    #[error("Invalid string length")]
    TooManyDeletes,
}

/// The most characters a text of the original can have.
const LONGEST_TEXT: f64 = 536_870_888.0;

/// Up to 41 small letters and hyphens, a letter first.
fn is_hold_reason(word: &str) -> bool {
    let is_known = |byte: u8| byte == b'-' || byte.is_ascii_lowercase();
    word.len() <= 41
        && word.starts_with(|first: char| first.is_ascii_lowercase())
        && word.bytes().all(is_known)
}

/// `formatHoldTraceLine`: the line for the log about one press of the dictation key. It has no word a page made up.
#[must_use]
pub fn format_hold_trace_line(trace: &Value) -> Option<String> {
    let word = |field: &str, valid: &dyn Fn(&str) -> bool| {
        let word = trace[field].as_str().filter(|word| valid(word));
        word.unwrap_or("-").to_owned()
    };
    let count = |field: &str| {
        let count = trace[field].as_f64();
        count.map_or_else(
            || "-".to_owned(),
            |count| Number::new(js::round(count)).to_string(),
        )
    };
    let phase = trace["phase"].as_str()?;
    if !matches!(phase, "press" | "end" | "refused") {
        return None;
    }
    Some(format!(
        "[dictation-hold] {phase} reason={} heldMs={} buttons={} target={}",
        word("reason", &is_hold_reason),
        count("heldMs"),
        count("buttons"),
        word("targetKind", &|word| matches!(word, "terminal" | "input")),
    ))
}

/// The text on one line.
fn on_one_line(text: &str) -> String {
    let mut line = String::with_capacity(text.len());
    let mut was_break = false;
    for character in text.chars() {
        let is_break = matches!(character, '\r' | '\n');
        if !is_break {
            line.push(character);
        } else if !was_break {
            line.push(' ');
        }
        was_break = is_break;
    }
    js::trim(&line).to_owned()
}

/// The keys that delete `count` characters. Nothing for what is no whole number above zero.
fn deletes(count: Option<Number>) -> Result<String, BadValue> {
    let count = count.map_or(0.0, Number::get);
    if count.fract() != 0.0 || count <= 0.0 {
        return Ok(String::new());
    }
    if count > LONGEST_TEXT {
        return Err(BadValue::TooManyDeletes);
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a whole number above zero, and not a large one"
    )]
    Ok("\x7f".repeat(count as usize))
}

pub struct TranscriptionParts {
    pub service: Arc<dyn Transcriber>,
    pub input: Rc<dyn DictatedInput>,
    pub terminal: Rc<dyn TerminalPaste>,
    pub microphone: Rc<dyn MicrophoneAccess>,
    /// Broadcasts `IPC.TRANSCRIBE_MODEL_PROGRESS`. The service may call it from any thread.
    pub model_progress: Arc<dyn Fn(&DictationModelProgress) + Send + Sync>,
    pub background: Rc<dyn Background>,
    pub platform: Platform,
}

/// `registerTranscriptionHandlers`
pub struct TranscriptionMessages<Window> {
    parts: TranscriptionParts,
    owners: Arc<SessionOwners<Window>>,
}

impl<Window: DictationWindow<Message = DictationText>> TranscriptionMessages<Window> {
    /// From here on the windows hear what the service has to say.
    #[must_use]
    pub fn new(parts: TranscriptionParts) -> Self {
        // The original's owners and its service are the same object to both.
        let sessions: Arc<dyn DictationSessions> = parts.service.clone();
        let owners = Arc::new(SessionOwners::new(sessions));
        let (heard, progress) = (owners.clone(), parts.model_progress.clone());
        parts.service.listen(Box::new(move |event| match event {
            ServiceEvent::Partial {
                dictation_session_id,
                text,
            } => heard.send_to_owner(
                &dictation_session_id.clone(),
                DictationText::Partial {
                    dictation_session_id,
                    text,
                },
            ),
            ServiceEvent::Final {
                dictation_session_id,
                text,
            } => heard.send_to_owner(
                &dictation_session_id.clone(),
                DictationText::Final {
                    dictation_session_id,
                    text,
                },
            ),
            ServiceEvent::ModelProgress(news) => progress(&news),
        }));
        Self { parts, owners }
    }

    /// `IPC.TRANSCRIBE_START`
    ///
    /// # Errors
    /// Why the engine did not start.
    pub async fn start(
        &self,
        window: &Window,
        options: DictationStartOptions,
    ) -> Result<DictationStartOutcome, Failure> {
        let service = &self.parts.service;
        let started = self
            .owners
            .start(window, async move || service.start(options).await);
        started.await
    }

    /// `IPC.TRANSCRIBE_STOP`: the text to keep.
    ///
    /// # Errors
    /// Why there is no text.
    pub async fn stop(
        &self,
        dictation_session_id: &str,
        expected_frames: Option<u64>,
    ) -> Result<String, Failure> {
        let text = self
            .parts
            .service
            .finalize(dictation_session_id, expected_frames);
        let text = text.await;
        self.owners.release(dictation_session_id);
        text
    }

    /// `IPC.TRANSCRIBE_CANCEL`
    pub fn cancel(&self, dictation_session_id: &str) {
        self.parts.service.cancel(dictation_session_id);
        self.owners.release(dictation_session_id);
    }

    /// `IPC.TRANSCRIBE_GET_INFO`
    pub async fn info(&self, config: &DictationConfig) -> DictationInfo {
        self.parts.service.info(config).await
    }

    /// `IPC.TRANSCRIBE_REQUEST_MIC`
    pub async fn request_microphone(&self) -> DictationMicPermission {
        if self.parts.platform != Platform::MacOs {
            return DictationMicPermission::Granted;
        }
        match self.parts.microphone.status().as_str() {
            "granted" => return DictationMicPermission::Granted,
            "denied" | "restricted" => return DictationMicPermission::Denied,
            _ => {}
        }
        match self.parts.microphone.ask().await {
            Ok(true) => DictationMicPermission::Granted,
            Ok(false) => DictationMicPermission::Denied,
            Err(_) => DictationMicPermission::Unavailable,
        }
    }

    /// `IPC.TRANSCRIBE_DOWNLOAD_MODEL`
    ///
    /// # Errors
    /// Why the model is not there.
    pub async fn download_model(&self, config: &DictationConfig) -> Result<(), Failure> {
        self.parts.service.download_model(config).await
    }

    /// `IPC.TRANSCRIBE_PREWARM`. It goes on by itself.
    pub fn prewarm(&self, config: Option<DictationConfig>) {
        let warming = self.parts.service.prewarm(config);
        self.parts.background.spawn(warming);
    }

    /// `IPC.TRANSCRIBE_AUDIO_CHUNK`
    ///
    /// # Errors
    /// When the sound ends in half a sample.
    pub fn audio_chunk(&self, chunk: &DictationAudioChunk) -> Result<(), Failure> {
        let (samples, rest) = chunk.pcm.0.as_chunks::<2>();
        if !rest.is_empty() {
            return Err(BadValue::HalfSample.into());
        }
        let pcm = samples.iter().map(|sample| i16::from_le_bytes(*sample));
        self.parts
            .service
            .ingest(&chunk.dictation_session_id, pcm.collect());
        Ok(())
    }

    /// `IPC.TRANSCRIBE_LIVE_WRITE`: types the text so far at the end of the prompt.
    pub fn live_write(&self, session_id: &str, payload: &str) {
        if !session_id.is_empty() && !payload.is_empty() {
            let end = self.parts.input.prompt_end_keys(session_id);
            self.parts
                .input
                .write(session_id, &format!("{end}{payload}"));
        }
    }

    /// `IPC.TRANSCRIBE_HOLD_TRACE`
    pub fn hold_trace(&self, trace: &Value) {
        if let Some(line) = format_hold_trace_line(trace) {
            tracing::warn!("{line}");
        }
    }

    /// `IPC.TRANSCRIBE_COMMIT`: types the text without sending it. Answers whether there was something to type.
    #[must_use]
    pub fn commit(&self, session_id: &str, text: &str) -> bool {
        let text = on_one_line(text);
        if session_id.is_empty() || text.is_empty() {
            return false;
        }
        self.parts.input.write(session_id, &text);
        true
    }

    /// `IPC.TRANSCRIBE_SUBMIT`: sends the text to the agent, in the place of the `erase_count` characters that
    /// were typed while the user spoke. Answers whether it was sent.
    ///
    /// # Errors
    /// When that number is larger than any text.
    pub async fn submit(
        &self,
        session_id: &str,
        text: &str,
        erase_count: Option<Number>,
    ) -> Result<bool, Failure> {
        let text = on_one_line(text);
        if session_id.is_empty() || text.is_empty() {
            return Ok(false);
        }
        let deletes = deletes(erase_count)?;
        let erase = self.parts.input.prompt_end_keys(session_id) + &deletes;
        if !erase.is_empty() {
            self.parts.input.write(session_id, &erase);
        }
        let options = PasteOptions {
            source: "dictation".to_owned(),
            is_from_person: true,
            ..PasteOptions::default()
        };
        let sent = self.parts.terminal.submit(session_id, &text, options);
        Ok(sent.await.is_ok())
    }
}

impl fmt::Debug for TranscriptionParts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TranscriptionParts")
            .finish_non_exhaustive()
    }
}

impl<Window> fmt::Debug for TranscriptionMessages<Window> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TranscriptionMessages")
            .finish_non_exhaustive()
    }
}
