//! The app's end of the dictation worker: starts it, asks it for things, and lets go of an idle one.
//!
//! Dictation has nothing to fall back on, so a request that fails is an error and never an empty text.

mod late;
mod parts;
mod process;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::Duration;

use tokio::runtime::Handle;
use tokio::sync::oneshot;
use tokio::task::AbortHandle;
use tokio::time::{Instant, timeout};

pub use late::{FinalizeTimeout, LateFinalize, LateOutcome};
pub use parts::{
    ClientParts, RestartPolicy, StartedWorker, WorkerEvent, WorkerLauncher, WorkerMemory,
    WorkerProcess, WorkerRun, WorkerStderr,
};
pub use process::WorkerProgram;

use crate::engines::FinalizeStep;
use crate::locks::lock;
use crate::messages::{EnsureEngine, WorkerReply, WorkerRequest};

/// A model of 2.7 GB takes long to load from a slow disk.
const LOAD_LIMIT: Duration = Duration::from_secs(120);
/// How long a press waits for its text. The request itself stays open a while longer.
const FINALIZE_LIMIT: Duration = Duration::from_secs(30);
/// How long a worker that holds more than the live model of the engine in use may idle. The speech
/// library never gives a model's memory back, so letting go of it means ending the process. A
/// worker with the live model alone is what makes a first press instant, and it stays.
const IDLE_LIMIT: Duration = Duration::from_secs(30 * 60);

/// Why a request failed. The user reads the text.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DictationError {
    /// There is no worker, and none may start now. It holds how the last one ended.
    #[error("Dictation is unavailable {}", .0.as_ref().map_or_else(|| "right now".to_owned(), |crash| format!("({crash})")))]
    Unavailable(Option<String>),
    #[error("The dictation worker did not respond in time")]
    TimedOut,
    /// The worker's own words.
    #[error("{0}")]
    Worker(String),
    #[error("The dictation worker exited unexpectedly")]
    WorkerExited,
    #[error("The dictation worker was shut down")]
    ShutDown,
    #[error("Dictation was turned off")]
    TurnedOff,
}

impl DictationError {
    /// The name the original's error has, which a report goes by.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Unavailable(_) => "DictationUnavailableError",
            Self::TimedOut => "DictationTimeoutError",
            Self::Worker(_) => "DictationWorkerError",
            Self::WorkerExited | Self::ShutDown => "DictationWorkerLostError",
            Self::TurnedOff => "DictationTurnedOffError",
        }
    }
}

/// Why a finalize gave no text.
#[derive(Debug, thiserror::Error)]
pub enum FinalizeError {
    /// The worker is still at it.
    #[error("{}", DictationError::TimedOut)]
    Late(FinalizeTimeout),
    #[error(transparent)]
    Failed(#[from] DictationError),
}

/// Why an idle worker was let go of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecycleReason {
    /// It holds more memory than a worker may.
    Ceiling,
    /// It served a session, and so holds the final model.
    ServedSession,
    /// A settings change made it load a second engine.
    EngineSwitch,
}

impl RecycleReason {
    fn as_str(self) -> &'static str {
        match self {
            Self::Ceiling => "ceiling",
            Self::ServedSession => "served-session",
            Self::EngineSwitch => "engine-switch",
        }
    }
}

/// What the client tells its owner, outside any request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientEvent {
    Partial {
        dictation_session_id: String,
        text: String,
    },
    /// The worker was let go of, and a small one can be warmed in its place.
    Recycled {
        reason: RecycleReason,
        /// The memory it held, in MiB, when it can be read.
        committed_mebibytes: Option<u64>,
    },
    /// The speech library refused this model's files.
    ModelLoadFailed { model_id: String },
}

type Listener = Box<dyn Fn(ClientEvent) + Send + Sync>;

/// How a request ended, and the step a finalize was on.
struct Settled {
    answer: Result<Option<String>, DictationError>,
    step: Option<FinalizeStep>,
}

struct Pending {
    settle: oneshot::Sender<Settled>,
    /// The session this request finalizes.
    finalizing: Option<String>,
}

/// The worker that runs now. Dropping it forgets all that is only true of this one.
struct Worker {
    number: u64,
    process: Arc<dyn WorkerProcess>,
    run: Arc<dyn WorkerRun>,
    served_session: bool,
    /// The engines it was asked to load.
    warmed_engine_keys: HashSet<String>,
    /// The sessions that were created and have not ended. It is never let go of while there is one:
    /// frames come with no request, so a long press looks idle.
    open_sessions: HashSet<String>,
    idle_timer: Option<IdleTimer>,
}

impl Worker {
    /// Why a worker under the ceiling is worth letting go of after a long quiet.
    fn long_idle_reason(&self) -> Option<RecycleReason> {
        if self.served_session {
            Some(RecycleReason::ServedSession)
        } else if self.warmed_engine_keys.len() > 1 {
            Some(RecycleReason::EngineSwitch)
        } else {
            None
        }
    }
}

struct IdleTimer {
    number: u64,
    task: AbortHandle,
}

impl Drop for IdleTimer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// What to do when an idle timer ends.
#[derive(Clone, Copy)]
enum IdleStep {
    /// Reads the memory once more. A worker can grow after its last answer, when a load goes on that
    /// nobody waits for.
    Look,
    Recycle(RecycleReason),
}

#[derive(Default)]
struct State {
    worker: Option<Worker>,
    /// By id, so in the order they were sent.
    pending: BTreeMap<u64, Pending>,
    /// How far the worker said it is with each session that is being finalized. As in the original, a
    /// session has one step however many finalizes it got, and a new finalize sets it back.
    finalize_steps: HashMap<String, Option<FinalizeStep>>,
    /// Counts workers, requests and timers.
    counter: u64,
    shut_down: bool,
}

impl State {
    fn next_number(&mut self) -> u64 {
        self.counter += 1;
        self.counter
    }

    fn is_idle(&self) -> bool {
        self.pending.is_empty()
            && self
                .worker
                .as_ref()
                .is_some_and(|worker| worker.open_sessions.is_empty())
    }

    fn close_session(&mut self, dictation_session_id: &str) {
        if let Some(worker) = &mut self.worker {
            worker.open_sessions.remove(dictation_session_id);
        }
    }

    /// Forgets the step of a session and gives it.
    fn take_step(&mut self, dictation_session_id: &str) -> Option<FinalizeStep> {
        self.finalize_steps.remove(dictation_session_id).flatten()
    }

    fn settle(&mut self, pending: Pending, answer: Result<Option<String>, DictationError>) {
        let step = pending
            .finalizing
            .and_then(|session| self.take_step(&session));
        // Nobody waits for a request whose caller gave up.
        let _ = pending.settle.send(Settled { answer, step });
    }

    fn fail_all(&mut self, error: &DictationError) {
        for pending in std::mem::take(&mut self.pending).into_values() {
            self.settle(pending, Err(error.clone()));
        }
    }

    /// Ends the worker on purpose. Its exit then comes from a worker that is no longer this one, and
    /// is no crash.
    fn kill_worker(&mut self) {
        if let Some(worker) = self.worker.take() {
            worker.process.send(WorkerRequest::Shutdown);
            worker.process.kill();
        }
    }
}

struct Inner {
    parts: ClientParts,
    runtime: Handle,
    listener: OnceLock<Listener>,
    state: Mutex<State>,
}

/// Talks to the dictation worker, and starts one when it is first needed. Clones share the worker.
///
/// Await a request to its end: one whose future is dropped counts as open for good.
#[derive(Clone)]
pub struct DictationClient(Arc<Inner>);

impl DictationClient {
    /// Call it inside the app's runtime. The other calls may come from any thread.
    pub fn new(parts: ClientParts) -> Self {
        Self(Arc::new(Inner {
            parts,
            runtime: Handle::current(),
            listener: OnceLock::new(),
            state: Mutex::default(),
        }))
    }

    /// Sets who hears of events. Only the first listener counts. It is called with no lock held.
    pub fn listen(&self, listener: impl Fn(ClientEvent) + Send + Sync + 'static) {
        let _ = self.0.listener.set(Box::new(listener));
    }

    /// Whether the worker crashed so often that no other is started for now.
    pub fn is_given_up(&self) -> bool {
        self.0.parts.policy.is_exhausted()
    }

    /// How the last worker crashed, for the settings.
    pub fn crash_reason(&self) -> Option<String> {
        self.0.parts.policy.last_crash()
    }

    /// Loads the engine and starts no session. The request is sent before this returns.
    pub fn ensure_warm(
        &self,
        engine: EnsureEngine,
    ) -> impl Future<Output = Result<(), DictationError>> + Send + use<> {
        let inner = Arc::clone(&self.0);
        let sent = inner.send_warm(engine);
        async move {
            let (id, answer) = sent?;
            let answer = inner.answer(id, answer).await;
            inner.arm_idle_timer(&mut inner.lock());
            answer
        }
    }

    /// Creates a session. Its texts come as [`ClientEvent::Partial`]. The request is sent before this
    /// returns.
    pub fn create_session(
        &self,
        dictation_session_id: &str,
        engine: EnsureEngine,
    ) -> impl Future<Output = Result<(), DictationError>> + Send + use<> {
        let inner = Arc::clone(&self.0);
        let dictation_session_id = dictation_session_id.to_owned();
        let sent = inner.send_create(&dictation_session_id, engine);
        async move {
            let (id, answer) = sent?;
            let answer = inner.answer(id, answer).await;
            let mut state = inner.lock();
            if answer.is_err() {
                state.close_session(&dictation_session_id);
            }
            inner.arm_idle_timer(&mut state);
            answer
        }
    }

    /// Sends one frame. With no worker it does nothing: the finalize then fails and says so.
    pub fn push(&self, dictation_session_id: &str, pcm: Vec<i16>) {
        if let Some(worker) = &self.0.lock().worker {
            worker.process.send(WorkerRequest::Push {
                dictation_session_id: dictation_session_id.to_owned(),
                pcm,
            });
        }
    }

    /// Ends a session and gives its text.
    pub async fn finalize(&self, dictation_session_id: &str) -> Result<String, FinalizeError> {
        let (id, mut answer, watch) = {
            let mut state = self.0.lock();
            let Some(worker) = &mut state.worker else {
                return Err(self.0.unavailable().into());
            };
            worker.idle_timer = None;
            let watch = late::WorkerWatch::new(Arc::clone(&worker.run));
            let (id, answer) = state.request(Some(dictation_session_id.to_owned()), |id| {
                WorkerRequest::Finalize {
                    id,
                    dictation_session_id: dictation_session_id.to_owned(),
                }
            })?;
            (id, answer, watch)
        };
        let settled = timeout(FINALIZE_LIMIT, &mut answer).await;
        let result = match settled {
            Ok(settled) => answer_of(settled)
                .map(Option::unwrap_or_default)
                .map_err(Into::into),
            Err(_) => {
                let session = dictation_session_id.to_owned();
                Err(FinalizeError::Late(
                    self.watch_late(id, session, answer, watch),
                ))
            }
        };
        let mut state = self.0.lock();
        state.close_session(dictation_session_id);
        // It does nothing while the request is still open. The end of the watch does it then.
        self.0.arm_idle_timer(&mut state);
        result
    }

    /// Drops a session without a text.
    pub fn cancel(&self, dictation_session_id: &str) {
        let mut state = self.0.lock();
        state.close_session(dictation_session_id);
        if let Some(worker) = &state.worker {
            worker.process.send(WorkerRequest::Cancel {
                dictation_session_id: dictation_session_id.to_owned(),
            });
        }
        self.0.arm_idle_timer(&mut state);
    }

    /// Lets go of every loaded engine and keeps the process.
    pub fn dispose_warm(&self) {
        if let Some(worker) = &self.0.lock().worker {
            worker.process.send(WorkerRequest::DisposeWarm);
        }
    }

    /// Ends the worker, because dictation was turned off. A later request starts another.
    pub fn release(&self) {
        let mut state = self.0.lock();
        state.fail_all(&DictationError::TurnedOff);
        state.kill_worker();
    }

    /// Ends the worker for good, because the app quits. It waits for nothing.
    pub fn dispose(&self) {
        let mut state = self.0.lock();
        state.shut_down = true;
        state.fail_all(&DictationError::ShutDown);
        state.kill_worker();
    }
}

/// A request that was sent: its id, and where its answer arrives.
type Sent = (u64, oneshot::Receiver<Settled>);

impl State {
    /// Sends a request to the worker.
    fn request(
        &mut self,
        finalizing: Option<String>,
        request: impl FnOnce(u64) -> WorkerRequest,
    ) -> Result<Sent, DictationError> {
        let id = self.next_number();
        let worker = self.worker.as_ref().ok_or(DictationError::WorkerExited)?;
        let (settle, answer) = oneshot::channel();
        if let Some(session) = &finalizing {
            self.finalize_steps.insert(session.clone(), None);
        }
        self.pending.insert(id, Pending { settle, finalizing });
        worker.process.send(request(id));
        Ok((id, answer))
    }
}

/// What a request was answered. The sender is only dropped after it answered.
fn answer_of(
    settled: Result<Settled, oneshot::error::RecvError>,
) -> Result<Option<String>, DictationError> {
    settled.map_or(Err(DictationError::WorkerExited), |settled| settled.answer)
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    fn emit(&self, event: ClientEvent) {
        if let Some(listener) = self.listener.get() {
            listener(event);
        }
    }

    fn unavailable(&self) -> DictationError {
        DictationError::Unavailable(self.parts.policy.last_crash())
    }

    /// The worker, started if there is none. Its idle timer stops.
    fn running_worker<'state>(
        self: &Arc<Self>,
        state: &'state mut State,
    ) -> Result<&'state mut Worker, DictationError> {
        if state.worker.is_none() {
            if state.shut_down || !self.parts.policy.may_start() {
                return Err(self.unavailable());
            }
            // A launcher starts tasks, and this can run on a thread outside the runtime.
            let _runtime = self.runtime.enter();
            let started = self.parts.launcher.launch().map_err(|error| {
                tracing::warn!("[transcription] dictation worker fork failed: {error}");
                self.parts.policy.start_failed();
                self.unavailable()
            })?;
            let number = state.next_number();
            let run = self.parts.policy.begin_run();
            if let Some(stderr) = started.stderr {
                run.capture_stderr(stderr);
            }
            self.runtime
                .spawn(follow(Arc::downgrade(self), number, started.events));
            state.worker = Some(Worker {
                number,
                process: started.process,
                run,
                served_session: false,
                warmed_engine_keys: HashSet::new(),
                open_sessions: HashSet::new(),
                idle_timer: None,
            });
        }
        let worker = state.worker.as_mut().ok_or(DictationError::WorkerExited)?;
        worker.idle_timer = None;
        Ok(worker)
    }

    fn send_warm(self: &Arc<Self>, engine: EnsureEngine) -> Result<Sent, DictationError> {
        let mut state = self.lock();
        let worker = self.running_worker(&mut state)?;
        // Before the answer: a load that failed or took too long can hold its memory too.
        worker.warmed_engine_keys.insert(engine.engine_key.clone());
        state.request(None, |id| WorkerRequest::Prewarm {
            id,
            engine: Box::new(engine),
        })
    }

    fn send_create(
        self: &Arc<Self>,
        dictation_session_id: &str,
        engine: EnsureEngine,
    ) -> Result<Sent, DictationError> {
        let mut state = self.lock();
        let worker = self.running_worker(&mut state)?;
        worker.served_session = true;
        worker.open_sessions.insert(dictation_session_id.to_owned());
        state.request(None, |id| WorkerRequest::CreateSession {
            id,
            dictation_session_id: dictation_session_id.to_owned(),
            engine: Box::new(engine),
        })
    }

    async fn answer(
        &self,
        id: u64,
        answer: oneshot::Receiver<Settled>,
    ) -> Result<(), DictationError> {
        match timeout(LOAD_LIMIT, answer).await {
            Ok(settled) => answer_of(settled).map(|_| ()),
            Err(_) => {
                self.lock().pending.remove(&id);
                Err(DictationError::TimedOut)
            }
        }
    }

    fn on_reply(&self, reply: WorkerReply) {
        let (id, answer) = match reply {
            WorkerReply::Partial {
                dictation_session_id,
                text,
            } => {
                return self.emit(ClientEvent::Partial {
                    dictation_session_id,
                    text,
                });
            }
            WorkerReply::ModelLoadFailed { model_id } => {
                return self.emit(ClientEvent::ModelLoadFailed { model_id });
            }
            WorkerReply::FinalizeStep {
                dictation_session_id,
                step,
            } => {
                if let Some(current) = self.lock().finalize_steps.get_mut(&dictation_session_id) {
                    *current = Some(step);
                }
                return;
            }
            WorkerReply::Result { id, text } => (id, Ok(text)),
            WorkerReply::Error { id, message } => (id, Err(DictationError::Worker(message))),
        };
        let mut state = self.lock();
        if let Some(pending) = state.pending.remove(&id) {
            state.settle(pending, answer);
        }
    }

    fn on_exit(&self, number: u64, exit_code: Option<i64>) {
        let mut state = self.lock();
        // Every worker that was ended on purpose is gone from the state by now, whatever the order
        // their exits arrive in.
        let Some(worker) = state.worker.take_if(|worker| worker.number == number) else {
            return;
        };
        state.fail_all(&DictationError::WorkerExited);
        worker.run.crashed(exit_code);
    }

    /// Starts the wait after which an idle worker is let go of, unless it runs already.
    fn arm_idle_timer(self: &Arc<Self>, state: &mut State) {
        if !state.is_idle()
            || state
                .worker
                .as_ref()
                .is_none_or(|worker| worker.idle_timer.is_some())
        {
            return;
        }
        let step = if self.is_over_ceiling(state) {
            IdleStep::Recycle(RecycleReason::Ceiling)
        } else {
            IdleStep::Look
        };
        self.start_idle_timer(state, self.parts.memory.heavy_idle_limit, step);
    }

    fn start_idle_timer(self: &Arc<Self>, state: &mut State, wait: Duration, step: IdleStep) {
        let number = state.next_number();
        let Some(worker) = &mut state.worker else {
            return;
        };
        let client = Arc::downgrade(self);
        let until = Instant::now() + wait;
        let task = self.runtime.spawn(async move {
            tokio::time::sleep_until(until).await;
            if let Some(client) = client.upgrade() {
                client.idle_timer_ended(number, step);
            }
        });
        worker.idle_timer = Some(IdleTimer {
            number,
            task: task.abort_handle(),
        });
    }

    fn idle_timer_ended(self: &Arc<Self>, number: u64, step: IdleStep) {
        let mut state = self.lock();
        let ended = state.worker.as_mut().and_then(|worker| {
            worker
                .idle_timer
                .take_if(|timer| timer.number == number)
                .map(|_| worker.long_idle_reason())
        });
        // A timer that was stopped as it ended is not this worker's any more.
        let Some(long_idle_reason) = ended.filter(|_| state.is_idle()) else {
            return;
        };
        let reason = match step {
            IdleStep::Recycle(reason) => reason,
            IdleStep::Look if self.is_over_ceiling(&state) => RecycleReason::Ceiling,
            IdleStep::Look => {
                if let Some(reason) = long_idle_reason {
                    let rest = IDLE_LIMIT.saturating_sub(self.parts.memory.heavy_idle_limit);
                    self.start_idle_timer(&mut state, rest, IdleStep::Recycle(reason));
                }
                return;
            }
        };
        let committed_mebibytes = self
            .committed_bytes(&state)
            .map(|bytes| (bytes + 512 * 1024) / (1024 * 1024));
        let commit =
            committed_mebibytes.map_or_else(|| "unknown".to_owned(), |size| format!("{size} MB"));
        tracing::info!(
            "[transcription] recycling the dictation worker ({}, commit {commit})",
            reason.as_str()
        );
        state.kill_worker();
        drop(state);
        self.emit(ClientEvent::Recycled {
            reason,
            committed_mebibytes,
        });
    }

    fn committed_bytes(&self, state: &State) -> Option<u64> {
        let process_id = state.worker.as_ref()?.process.id()?;
        (self.parts.memory.committed_bytes)(process_id)
    }

    fn is_over_ceiling(&self, state: &State) -> bool {
        self.committed_bytes(state)
            .is_some_and(|bytes| bytes > self.parts.memory.ceiling_bytes)
    }
}

/// Passes on what one worker says until it is gone.
async fn follow(
    client: Weak<Inner>,
    number: u64,
    mut events: tokio::sync::mpsc::UnboundedReceiver<WorkerEvent>,
) {
    let mut exit_code = None;
    while let Some(event) = events.recv().await {
        match event {
            WorkerEvent::Reply(reply) => {
                let Some(client) = client.upgrade() else {
                    return;
                };
                client.on_reply(reply);
            }
            WorkerEvent::Exited(code) => {
                exit_code = code;
                break;
            }
        }
    }
    if let Some(client) = client.upgrade() {
        client.on_exit(number, exit_code);
    }
}
