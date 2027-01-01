//! `stdin-json-session.ts`: a session with a CLI that reads one question per line and prints JSON lines.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use kangentic_shared_domain::js;
use tokio::sync::oneshot;
use tokio::task::AbortHandle;

use super::{AnswerSession, AnswerStreamEvent, OnAnswerEvent};
use crate::agent::cli::cli_print::{CliRuns, CliStart, after_colon, stderr_excerpt, stop_cli};
use crate::agent::cli::cli_target::CliRunError;
use crate::process::{ChildEvent, NodeError};
use crate::text_decoder::Utf8Decoder;
use crate::utility_process::off_main_cli::{ChildStopper, OffMainChild};
use crate::{SharedAnswer, lock};
use kangentic_shared_types::text_enum;

const STDERR_TAIL_CHARS: usize = 8_192;

text_enum! {
    /// `AnswerSessionFailure`
    pub enum AnswerSessionFailure {
        Exited = "exited",
        Disposed = "disposed",
        Timeout = "timeout",
        Budget = "budget",
        Agent = "agent",
        Busy = "busy",
    }
}

/// `AnswerSessionError`
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct AnswerSessionError {
    pub message: String,
    pub failure: AnswerSessionFailure,
    /// None of the answer was seen yet, so the question can be asked again elsewhere.
    pub before_text: bool,
}

impl AnswerSessionError {
    fn new(message: impl Into<String>, failure: AnswerSessionFailure, before_text: bool) -> Self {
        Self {
            message: message.into(),
            failure,
            before_text,
        }
    }
}

/// Reads one line of an answer. Each question gets a new one.
pub type ReduceLine = Box<dyn FnMut(&str) -> Vec<AnswerStreamEvent> + Send>;

/// The answer in all the lines of a turn, or what the agent says went wrong.
pub type ExtractAnswer = Box<dyn Fn(&str) -> Result<String, String> + Send + Sync>;
/// Is given a line.
pub type OnLine = Box<dyn Fn(&str) + Send + Sync>;

/// `StdinJsonSessionOptions`, which are how one CLI talks.
///
/// The original has a default for the last two, `ANSWER_TIMEOUT_MS` and `ANSWER_STREAM_OUTPUT_BUDGET` of
/// `cli-answer.ts`, which another crate owns.
pub struct StdinJsonSessionOptions {
    pub start: CliStart,
    /// A question as the line that asks it.
    pub format_turn: Box<dyn Fn(&str) -> String + Send + Sync>,
    pub create_reducer: Box<dyn Fn() -> ReduceLine + Send + Sync>,
    pub is_turn_end: Box<dyn Fn(&str) -> bool + Send + Sync>,
    pub extract_answer: ExtractAnswer,
    /// Is given every line, also between questions.
    pub on_line: Option<OnLine>,
    pub turn_timeout: Duration,
    /// In UTF-16 units.
    pub turn_output_budget: usize,
}

/// What the lines of one turn go to.
struct TurnReader {
    lines: Vec<String>,
    size: usize,
    reduce: ReduceLine,
    on_event: Option<OnAnswerEvent>,
}

struct Turn {
    number: u64,
    reader: Arc<Mutex<TurnReader>>,
    saw_text: Arc<AtomicBool>,
    answer: oneshot::Sender<Result<String, AnswerSessionError>>,
    timer: AbortHandle,
}

#[derive(Default)]
struct State {
    is_over: bool,
    disposed: bool,
    turn: Option<Turn>,
    turns: u64,
}

struct Session {
    options: StdinJsonSessionOptions,
    child: ChildStopper,
    state: Mutex<State>,
    ready: SharedAnswer<Result<(), NodeError>>,
    exited: SharedAnswer<()>,
}

/// `openStdinJsonSession(options)`: starts the CLI. Has to be called inside a tokio runtime.
///
/// # Errors
/// When the CLI's place starts nothing this way.
pub fn open_stdin_json_session(
    runs: &CliRuns,
    options: StdinJsonSessionOptions,
) -> Result<Arc<dyn AnswerSession>, CliRunError> {
    let run = runs.spawn_cli(&options.start)?;
    let (started, ready) = oneshot::channel();
    let (ended, exited) = oneshot::channel();
    let session = Arc::new(Session {
        options,
        child: run.stopper.clone(),
        state: Mutex::default(),
        ready: once_told(ready),
        exited: once_told(exited),
    });
    tokio::spawn(Arc::clone(&session).listen(run, started, ended));
    Ok(Arc::new(session))
}

/// Waits forever for what is never told, as a promise nobody resolves.
fn once_told<T: Clone + Send + Sync + 'static>(told: oneshot::Receiver<T>) -> SharedAnswer<T> {
    let answer = async {
        match told.await {
            Ok(value) => value,
            Err(_) => std::future::pending().await,
        }
    };
    answer.boxed().shared()
}

impl Session {
    async fn listen(
        self: Arc<Self>,
        mut run: OffMainChild,
        started: oneshot::Sender<Result<(), NodeError>>,
        ended: oneshot::Sender<()>,
    ) {
        let mut started = Some(started);
        let (mut stdout, mut stderr) = (Utf8Decoder::new(), Utf8Decoder::new());
        let mut partial_line = String::new();
        let mut stderr_tail = String::new();
        while let Some(event) = run.child.events.recv().await {
            match event {
                ChildEvent::Spawned => {
                    if let Some(started) = started.take() {
                        let _ = started.send(Ok(()));
                    }
                }
                ChildEvent::Stdout(chunk) => {
                    partial_line.push_str(&stdout.write(&chunk));
                    while let Some(newline) = partial_line.find('\n') {
                        let line: String = partial_line.drain(..=newline).collect();
                        let line = line.strip_suffix('\n').unwrap_or(&line);
                        self.handle_line(line.strip_suffix('\r').unwrap_or(line));
                    }
                }
                ChildEvent::Stderr(chunk) => {
                    stderr_tail.push_str(&stderr.write(&chunk));
                    stderr_tail = js::last_units(&stderr_tail, STDERR_TAIL_CHARS).to_owned();
                }
                ChildEvent::Failed(error) => {
                    lock(&self.state).is_over = true;
                    self.fail_turn(AnswerSessionFailure::Exited, &error.message);
                    if let Some(started) = started.take() {
                        let _ = started.send(Err(error));
                    }
                }
                ChildEvent::Exit(status) => {
                    let disposed = {
                        let mut state = lock(&self.state);
                        state.is_over = true;
                        state.disposed
                    };
                    let code = status
                        .code
                        .map_or_else(String::new, |code| code.to_string());
                    let excerpt = after_colon(&stderr_excerpt(&stderr_tail));
                    let exited = format!("the agent exited {code}{excerpt}");
                    let message = if disposed {
                        "the answering process was stopped"
                    } else {
                        js::trim(&exited)
                    };
                    self.fail_turn(AnswerSessionFailure::Exited, message);
                }
                ChildEvent::Close(_) => break,
                ChildEvent::StdinFailed(_) => {}
            }
        }
        let _ = ended.send(());
    }

    /// Ends the turn that is going on.
    fn take_turn(&self) -> Option<Turn> {
        let turn = lock(&self.state).turn.take()?;
        turn.timer.abort();
        Some(turn)
    }

    fn fail_turn(&self, failure: AnswerSessionFailure, message: &str) {
        fail(self.take_turn(), failure, message);
    }

    /// Fails a turn and ends the session with it, unless that turn is over. Whoever hears of the failure
    /// finds the session ended.
    fn end_over_turn(&self, number: u64, failure: AnswerSessionFailure, message: &str) {
        let turn = {
            let mut state = lock(&self.state);
            let turn = state.turn.take_if(|turn| turn.number == number);
            if turn.is_some() {
                state.disposed = true;
                state.is_over = true;
            }
            turn
        };
        let Some(turn) = turn else {
            return;
        };
        turn.timer.abort();
        fail(Some(turn), failure, message);
        self.stop();
    }

    /// Whether more of the answer still belongs to the turn. A turn can end on another thread, and one that
    /// ended before any text was seen has said so.
    fn sees_text(&self, number: u64, saw_text: &AtomicBool) -> bool {
        let state = lock(&self.state);
        if state
            .turn
            .as_ref()
            .is_some_and(|turn| turn.number == number)
        {
            saw_text.store(true, Ordering::SeqCst);
        }
        saw_text.load(Ordering::SeqCst)
    }

    fn finish_turn(&self) {
        let Some(turn) = self.take_turn() else {
            return;
        };
        let lines = lock(&turn.reader).lines.join("\n");
        // `cleanAnswerOutput` of `cli-answer.ts` only trims.
        let message = match (self.options.extract_answer)(&lines) {
            Ok(answer) if js::trim(&answer).is_empty() => "the agent returned nothing".to_owned(),
            Ok(answer) => {
                let _ = turn.answer.send(Ok(js::trim(&answer).to_owned()));
                return;
            }
            Err(message) => message,
        };
        fail(Some(turn), AnswerSessionFailure::Agent, &message);
    }

    fn handle_line(&self, line: &str) {
        if js::trim(line).is_empty() {
            return;
        }
        if let Some(on_line) = &self.options.on_line {
            on_line(line);
        }
        let turn = lock(&self.state).turn.as_ref().map(|turn| {
            let (reader, saw_text) = (Arc::clone(&turn.reader), Arc::clone(&turn.saw_text));
            (turn.number, reader, saw_text)
        });
        let Some((number, reader, saw_text)) = turn else {
            return;
        };
        // Only this function and `finish_turn` lock it, one after the other, so a callback may end the
        // session.
        let mut reader = lock(&reader);
        reader.lines.push(line.to_owned());
        reader.size += js::length(line);
        if reader.size > self.options.turn_output_budget {
            let message = "the answer ran past its output budget";
            self.end_over_turn(number, AnswerSessionFailure::Budget, message);
            return;
        }
        for event in (reader.reduce)(line) {
            if matches!(event, AnswerStreamEvent::Text { .. }) && !self.sees_text(number, &saw_text)
            {
                continue;
            }
            if let Some(on_event) = &mut reader.on_event {
                on_event(event);
            }
        }
        drop(reader);
        if (self.options.is_turn_end)(line) {
            self.finish_turn();
        }
    }

    /// `dispose()`
    fn end(&self) {
        {
            let mut state = lock(&self.state);
            if state.disposed {
                return;
            }
            state.disposed = true;
            state.is_over = true;
        }
        self.fail_turn(
            AnswerSessionFailure::Disposed,
            "the answering process was stopped",
        );
        self.stop();
    }

    fn stop(&self) {
        self.child.handle().end_stdin();
        stop_cli(&self.child);
    }
}

fn fail(turn: Option<Turn>, failure: AnswerSessionFailure, message: &str) {
    if let Some(turn) = turn {
        let before_text = !turn.saw_text.load(Ordering::SeqCst);
        let error = AnswerSessionError::new(message, failure, before_text);
        // Nobody may be waiting any more.
        let _ = turn.answer.send(Err(error));
    }
}

/// The session as its callers hold it.
impl AnswerSession for Arc<Session> {
    fn ready(&self) -> SharedAnswer<Result<(), NodeError>> {
        self.ready.clone()
    }

    fn exited(&self) -> SharedAnswer<()> {
        self.exited.clone()
    }

    fn is_alive(&self) -> bool {
        !lock(&self.state).is_over
    }

    fn is_busy(&self) -> bool {
        lock(&self.state).turn.is_some()
    }

    fn ask(
        &self,
        prompt: &str,
        on_event: Option<OnAnswerEvent>,
    ) -> BoxFuture<'static, Result<String, AnswerSessionError>> {
        let refuse = |message, failure| {
            let error = AnswerSessionError::new(message, failure, true);
            futures_util::future::ready(Err(error)).boxed()
        };
        let reduce = (self.options.create_reducer)();
        let (answer, answered) = oneshot::channel();
        {
            let mut state = lock(&self.state);
            if state.is_over {
                let failure = if state.disposed {
                    AnswerSessionFailure::Disposed
                } else {
                    AnswerSessionFailure::Exited
                };
                return refuse("the answering process has ended", failure);
            }
            if state.turn.is_some() {
                return refuse(
                    "a question is already in flight",
                    AnswerSessionFailure::Busy,
                );
            }
            state.turns += 1;
            let number = state.turns;
            let session = Self::clone(self);
            let timer = tokio::spawn(async move {
                tokio::time::sleep(session.options.turn_timeout).await;
                session.end_over_turn(number, AnswerSessionFailure::Timeout, "the agent timed out");
            });
            state.turn = Some(Turn {
                number,
                reader: Arc::new(Mutex::new(TurnReader {
                    lines: Vec::new(),
                    size: 0,
                    reduce,
                    on_event,
                })),
                saw_text: Arc::default(),
                answer,
                timer: timer.abort_handle(),
            });
        }
        let line = format!("{}\n", (self.options.format_turn)(prompt));
        self.child.handle().write_stdin(line.as_bytes());
        let ended = "the answering process has ended";
        let ended = AnswerSessionError::new(ended, AnswerSessionFailure::Exited, true);
        async move { answered.await.unwrap_or(Err(ended)) }.boxed()
    }

    fn dispose(&self) {
        self.end();
    }
}

#[cfg(test)]
mod tests;
