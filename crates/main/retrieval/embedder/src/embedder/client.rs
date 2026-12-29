//! The app's end of the embedding worker (`embed-client.ts`): starts it, asks it for vectors, and lets go of an
//! idle one.
//!
//! No failure is an error here. Whatever goes wrong, the answer is None, and the search goes by words alone.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::telemetry::Telemetry;
use kangentic_agent_common::utility_process::commit_ceiling::{
    HEAVY_IDLE_SHUTDOWN_MS, ProcessMemory, WORKER_COMMIT_CEILING_BYTES, read_process_commit_bytes,
};
use kangentic_agent_common::utility_process::restart_policy::{
    UtilityCrashCause, UtilityCrashDetail, UtilityCrashRun, UtilityRestartPolicy,
    UtilityRestartPolicyOptions,
};
use kangentic_agent_common::utility_process::stderr_tail::{
    StderrSource, StderrTail, capture_worker_stderr,
};
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_analytics::analytics::handled_report::{
    ErrorReports, ReportDetails, send_handled_failure,
};
use kangentic_config::outside::Later;
use kangentic_retrieval_index::types::{EmbedOptions, Embedded, Embedder};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_content::retrieval::embedding_models::EmbeddingModelDef;
use kangentic_shared_types::KnowledgeGraphAcceleration;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::AbortHandle;
use tokio::time::{sleep, timeout};

use super::messages::{EmbedInit, EmbedReply, EmbedRequest};
use super::process::{EmbedWorkerEvent, EmbedWorkerLauncher, EmbedWorkerProcess};
use crate::lock;

/// How many requests may wait for the worker before a new one is turned away.
const QUEUE_CAP: usize = 64;
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
/// Loading a model can take far longer than a request may.
const INIT_TIMEOUT: Duration = Duration::from_secs(120);
/// How long an idle worker is kept. onnxruntime gives its memory back only when the process ends, and starting
/// again costs seconds.
pub const IDLE_SHUTDOWN: Duration = Duration::from_secs(30 * 60);
/// The same for a worker that holds more memory than one may.
pub const HEAVY_IDLE_SHUTDOWN: Duration = Duration::from_millis(HEAVY_IDLE_SHUTDOWN_MS);
const MAX_CRASHES: usize = 3;
const SERVICE_NAME: &str = "kangentic-embeddings";

type Vectors = Option<Vec<Vec<f32>>>;

/// What the engine asks of a worker's client.
pub trait EmbedWorkerClient: Embedder {
    /// Embeds without the hurry of a question: it waits for a model that loads, however long that takes, and
    /// [`Self::wait_for_interactive_idle`] does not count it.
    fn embed_in_background(&self, texts: Vec<String>) -> Later<Embedded>;
    /// While held, an idle worker stays.
    fn set_warm_hold(&self, hold: bool);
    /// Starts the worker ahead of a question. Ends when it is ready, or failed.
    fn prewarm(&self) -> Later<()>;
    /// Ends once no question is on its way.
    fn wait_for_interactive_idle(&self) -> Later<()>;
    /// Ends the worker for good. It waits for nothing.
    fn dispose(&self);
    /// It crashed too often, and no other is started for now.
    fn is_crashed(&self) -> bool;
    /// How it crashed last, for the settings.
    fn crash_reason(&self) -> Option<String>;
    /// It could not load onnxruntime, and stays off until the app starts again.
    fn has_load_failed(&self) -> bool;
    /// What the worker runs on, such as `dml`. None before it is ready.
    fn active_device(&self) -> Option<String>;
}

/// What to run on for a setting, the best first.
pub fn resolve_device_chain(
    acceleration: KnowledgeGraphAcceleration,
    platform: Platform,
) -> Vec<&'static str> {
    if acceleration == KnowledgeGraphAcceleration::Cpu {
        return vec!["cpu"];
    }
    vec![
        if platform.is_windows() {
            "dml"
        } else {
            "webgpu"
        },
        "cpu",
    ]
}

/// The app around the clients.
pub struct EmbedClientParts {
    pub launcher: Arc<dyn EmbedWorkerLauncher>,
    pub telemetry: Arc<dyn Telemetry>,
    /// The app's only one.
    pub crash_run: Arc<UtilityCrashRun>,
    pub clock: Arc<dyn Clock>,
    pub memory: Arc<dyn ProcessMemory>,
    pub reports: Arc<dyn ErrorReports>,
    /// `embedding_models_dir`
    pub models_dir: PathBuf,
    /// Where onnxruntime is.
    pub library_dir: PathBuf,
    /// Taken out of what the worker printed.
    pub home_directory: String,
    pub platform: Platform,
    pub is_packaged: bool,
}

/// Makes the clients. The app has one, because a model that does not load is reported once in a run.
#[derive(Clone)]
pub struct EmbedClients(Arc<Shared>);

struct Shared {
    parts: EmbedClientParts,
    init_failure_reported: AtomicBool,
}

impl EmbedClients {
    pub fn new(parts: EmbedClientParts) -> Self {
        Self(Arc::new(Shared {
            parts,
            init_failure_reported: AtomicBool::new(false),
        }))
    }

    /// A client for this model. It starts no worker yet. Call it inside the app's runtime.
    pub fn client(
        &self,
        model: &'static EmbeddingModelDef,
        acceleration: KnowledgeGraphAcceleration,
    ) -> EmbedClient {
        let parts = &self.0.parts;
        let options = UtilityRestartPolicyOptions {
            max_crashes: MAX_CRASHES,
            clock: Arc::clone(&parts.clock),
            // A library that is not there fails the same way every time.
            latch_on_load_failure: true,
            ..UtilityRestartPolicyOptions::new(SERVICE_NAME)
        };
        EmbedClient(Arc::new(Inner {
            shared: Arc::clone(&self.0),
            model,
            devices: resolve_device_chain(acceleration, parts.platform),
            policy: UtilityRestartPolicy::new(
                options,
                Arc::clone(&parts.telemetry),
                Arc::clone(&parts.crash_run),
            ),
            runtime: Handle::current(),
            state: Mutex::default(),
        }))
    }
}

/// Clones share the worker.
#[derive(Clone)]
pub struct EmbedClient(Arc<Inner>);

struct Inner {
    shared: Arc<Shared>,
    model: &'static EmbeddingModelDef,
    devices: Vec<&'static str>,
    policy: UtilityRestartPolicy,
    runtime: Handle,
    state: Mutex<State>,
}

/// The worker that runs now.
struct Worker {
    number: u64,
    process: Arc<dyn EmbedWorkerProcess>,
    stderr: StderrTail,
    /// Whether the model loaded, set once. Those who ask later get the same answer.
    ready: watch::Sender<Option<bool>>,
    /// It has said neither that it is ready nor that it cannot be.
    is_loading: bool,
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
    /// Reads the memory once more, because a worker can grow after its last answer.
    Look,
    End,
}

#[derive(Default)]
struct State {
    worker: Option<Worker>,
    pending: BTreeMap<u64, oneshot::Sender<Vectors>>,
    last_request: u64,
    /// Counts workers and timers.
    counter: u64,
    is_disposed: bool,
    idle_timer: Option<IdleTimer>,
    active_device: Option<String>,
    warm_hold: bool,
    /// The questions on their way, those that wait for the model to load included.
    questions: usize,
    idle_waiters: Vec<oneshot::Sender<()>>,
}

impl State {
    fn next_number(&mut self) -> u64 {
        self.counter += 1;
        self.counter
    }

    fn fail_pending(&mut self) {
        for answer in std::mem::take(&mut self.pending).into_values() {
            // Nobody waits for a request that took too long.
            let _ = answer.send(None);
        }
    }

    /// Ends the worker on purpose. Its exit then comes from a worker that is no longer this one, and is no
    /// crash. Whoever waits for it to be ready hears at once that it will not be.
    fn kill_worker(&mut self) {
        self.active_device = None;
        if let Some(worker) = self.worker.take() {
            worker.process.send(EmbedRequest::Shutdown);
            worker.process.kill();
        }
    }
}

/// Whether the model loaded. None when no worker may start.
type Readiness = Option<watch::Receiver<Option<bool>>>;

async fn is_ready(readiness: Readiness) -> bool {
    let Some(mut readiness) = readiness else {
        return false;
    };
    // The sender goes with its worker.
    readiness
        .wait_for(Option::is_some)
        .await
        .is_ok_and(|ready| *ready == Some(true))
}

/// One question on its way. Dropping it wakes those who wait for the last one.
struct Question(Arc<Inner>);

impl Drop for Question {
    fn drop(&mut self) {
        let mut state = lock(&self.0.state);
        state.questions -= 1;
        if state.questions == 0 {
            for waiter in std::mem::take(&mut state.idle_waiters) {
                // Whoever waited has given up.
                let _ = waiter.send(());
            }
        }
    }
}

impl Inner {
    /// Starts the request, and goes on with it when the caller stops waiting.
    fn embed(
        self: &Arc<Self>,
        texts: Vec<String>,
        limit: Duration,
        is_query: bool,
        background: bool,
    ) -> Later<Embedded> {
        if texts.is_empty() {
            return Box::pin(std::future::ready(Ok(Some(Vec::new()))));
        }
        let (question, readiness) = {
            let mut state = lock(&self.state);
            if state.is_disposed || self.policy.exhausted() || state.pending.len() >= QUEUE_CAP {
                return Box::pin(std::future::ready(Ok(None)));
            }
            let question = (!background).then(|| {
                state.questions += 1;
                Question(Arc::clone(self))
            });
            (question, self.ensure_ready(&mut state))
        };
        let inner = Arc::clone(self);
        let request = self.runtime.spawn(async move {
            // A question spends its own time on a model that loads, and the load goes on for the next one.
            let ready = if background {
                is_ready(readiness).await
            } else {
                timeout(limit, is_ready(readiness)).await.unwrap_or(false)
            };
            let vectors = if ready {
                inner.ask(texts, limit, is_query).await
            } else {
                None
            };
            drop(question);
            vectors
        });
        Box::pin(async move { Ok(request.await.unwrap_or(None)) })
    }

    async fn ask(self: &Arc<Self>, texts: Vec<String>, limit: Duration, is_query: bool) -> Vectors {
        let sent = {
            let mut state = lock(&self.state);
            if state.is_disposed {
                return None;
            }
            state.idle_timer = None;
            state.send(texts, is_query)
        };
        let vectors = match sent {
            None => None,
            Some((id, answer)) => match timeout(limit, answer).await {
                Ok(answer) => answer.unwrap_or(None),
                Err(_) => {
                    lock(&self.state).pending.remove(&id);
                    None
                }
            },
        };
        self.arm_idle_timer(&mut lock(&self.state));
        vectors
    }

    /// Starts and loads the worker, unless there is one.
    fn ensure_ready(self: &Arc<Self>, state: &mut State) -> Readiness {
        if state.is_disposed {
            return None;
        }
        if let Some(worker) = &state.worker {
            return Some(worker.ready.subscribe());
        }
        if !self.policy.may_spawn() {
            return None;
        }
        // A launcher starts tasks, and this can run on a thread outside the runtime.
        let _runtime = self.runtime.enter();
        let parts = &self.shared.parts;
        let started = match parts.launcher.launch() {
            Ok(started) => started,
            Err(error) => {
                tracing::warn!("[retrieval] embed worker fork failed: {error}");
                let detail = UtilityCrashDetail::new(UtilityCrashCause::ForkFailed);
                self.policy.record_crash(None, None, Some(detail));
                return None;
            }
        };
        let stderr = StderrTail::new(&parts.home_directory, parts.platform);
        capture_worker_stderr(started.stderr, &stderr, !parts.is_packaged);
        let number = state.next_number();
        self.runtime
            .spawn(follow(Arc::downgrade(self), number, started.events));
        let (ready, readiness) = watch::channel(None);
        let client = Arc::downgrade(self);
        self.runtime.spawn(async move {
            sleep(INIT_TIMEOUT).await;
            if let Some(client) = client.upgrade()
                && let Some(worker) = lock(&client.state).worker_mut(number)
            {
                set_ready(&worker.ready, false);
            }
        });
        started.process.send(EmbedRequest::Init(EmbedInit {
            model_id: self.model.hf_id.to_owned(),
            model_dir: parts.models_dir.clone(),
            library_dir: parts.library_dir.clone(),
            dtype: self.model.dtype,
            pooling: self.model.pooling,
            query_prefix: self.model.query_prefix.to_owned(),
            devices: self
                .devices
                .iter()
                .map(|device| (*device).to_owned())
                .collect(),
        }));
        state.worker = Some(Worker {
            number,
            process: started.process,
            stderr,
            ready,
            is_loading: true,
        });
        Some(readiness)
    }

    fn on_reply(self: &Arc<Self>, number: u64, reply: EmbedReply) {
        let mut state = lock(&self.state);
        match reply {
            EmbedReply::Ready { device } => {
                let Some(worker) = state.worker_mut(number) else {
                    return;
                };
                let was_loading = std::mem::take(&mut worker.is_loading);
                set_ready(&worker.ready, true);
                state.active_device = Some(device);
                // Also when it is ready too late. Nobody else would let go of a worker whose callers gave up.
                if was_loading {
                    self.arm_idle_timer(&mut state);
                }
            }
            EmbedReply::Error { id: None, message } => {
                // Kept from the original: the worker stays, and so does this answer. Every later request gets
                // None until the app starts again or the settings change.
                if let Some(worker) = state.worker_mut(number) {
                    worker.is_loading = false;
                    set_ready(&worker.ready, false);
                }
                drop(state);
                tracing::warn!("[retrieval] embed worker init failed: {message}");
                self.shared.report_init_failure();
            }
            EmbedReply::Result { id, vectors } => state.settle(id, Some(vectors)),
            EmbedReply::Error { id: Some(id), .. } => state.settle(id, None),
        }
    }

    fn on_exit(&self, number: u64, exit_code: Option<i64>) {
        let mut state = lock(&self.state);
        // A worker that was ended on purpose is gone from the state by now, whatever the order the exits come in.
        if state.worker_mut(number).is_none() {
            return;
        }
        let Some(worker) = state.worker.take() else {
            return;
        };
        state.idle_timer = None;
        state.active_device = None;
        state.fail_pending();
        let stderr = Arc::new(worker.stderr.clone()) as Arc<dyn StderrSource>;
        self.policy.record_crash(exit_code, Some(stderr), None);
        // Only now: whoever waited may ask at once whether another may start.
        drop(worker);
    }

    /// Starts the wait after which an idle worker is let go of, unless it runs already. The dictation client does
    /// the same, so a change to one belongs in both.
    fn arm_idle_timer(self: &Arc<Self>, state: &mut State) {
        let stays = state.is_disposed || state.warm_hold || state.idle_timer.is_some();
        if stays || state.worker.is_none() || !state.pending.is_empty() {
            return;
        }
        let step = if self.is_over_ceiling(state) {
            IdleStep::End
        } else {
            IdleStep::Look
        };
        self.start_idle_timer(state, HEAVY_IDLE_SHUTDOWN, step);
    }

    fn start_idle_timer(self: &Arc<Self>, state: &mut State, wait: Duration, step: IdleStep) {
        let number = state.next_number();
        let client = Arc::downgrade(self);
        let _runtime = self.runtime.enter();
        // Made here and not in the task, so that the time starts now.
        let wait = sleep(wait);
        let task = self.runtime.spawn(async move {
            wait.await;
            if let Some(client) = client.upgrade() {
                client.idle_timer_ended(number, step);
            }
        });
        state.idle_timer = Some(IdleTimer {
            number,
            task: task.abort_handle(),
        });
    }

    fn idle_timer_ended(self: &Arc<Self>, number: u64, step: IdleStep) {
        let mut state = lock(&self.state);
        // A timer that was stopped as it ended counts for nothing.
        let ended = state.idle_timer.take_if(|timer| timer.number == number);
        if ended.is_none() || state.worker.is_none() || !state.pending.is_empty() {
            return;
        }
        match step {
            IdleStep::Look if !self.is_over_ceiling(&state) => {
                self.start_idle_timer(
                    &mut state,
                    IDLE_SHUTDOWN - HEAVY_IDLE_SHUTDOWN,
                    IdleStep::End,
                );
            }
            IdleStep::Look | IdleStep::End => state.kill_worker(),
        }
    }

    fn is_over_ceiling(&self, state: &State) -> bool {
        state
            .worker
            .as_ref()
            .and_then(|worker| worker.process.id())
            .and_then(|id| read_process_commit_bytes(&*self.shared.parts.memory, id))
            .is_some_and(|bytes| bytes > WORKER_COMMIT_CEILING_BYTES)
    }
}

/// The first answer stays.
fn set_ready(ready: &watch::Sender<Option<bool>>, is_ready: bool) {
    ready.send_if_modified(|answer| {
        let is_first = answer.is_none();
        answer.get_or_insert(is_ready);
        is_first
    });
}

impl State {
    fn worker_mut(&mut self, number: u64) -> Option<&mut Worker> {
        self.worker
            .as_mut()
            .filter(|worker| worker.number == number)
    }

    fn send(
        &mut self,
        texts: Vec<String>,
        is_query: bool,
    ) -> Option<(u64, oneshot::Receiver<Vectors>)> {
        let worker = self.worker.as_ref()?;
        self.last_request += 1;
        let id = self.last_request;
        let (settle, answer) = oneshot::channel();
        self.pending.insert(id, settle);
        worker.process.send(EmbedRequest::Embed {
            id,
            texts,
            is_query,
        });
        Some((id, answer))
    }

    fn settle(&mut self, id: u64, vectors: Vectors) {
        if let Some(answer) = self.pending.remove(&id) {
            // Whoever asked has given up.
            let _ = answer.send(vectors);
        }
    }
}

impl Shared {
    /// Once in a run. What the worker said names the model's folder, so only fixed words go.
    fn report_init_failure(&self) {
        if self.init_failure_reported.swap(true, Ordering::Relaxed) {
            return;
        }
        let error = CaughtError {
            name: Some("EmbedWorkerInitError".to_owned()),
            message: "The embedding worker could not initialize".to_owned(),
            ..CaughtError::default()
        };
        let facts = Facts {
            error,
            ..Facts::default()
        };
        let details = ReportDetails {
            tags: [("stage".to_owned(), "init".to_owned())]
                .into_iter()
                .collect(),
            fingerprint: Some(vec!["embed-worker".to_owned(), "init".to_owned()]),
            ..ReportDetails::default()
        };
        send_handled_failure(
            &*self.parts.reports,
            "embed_worker",
            &Caught::new(facts, None),
            details,
        );
    }
}

/// Passes on what one worker says until it is gone.
async fn follow(
    client: Weak<Inner>,
    number: u64,
    mut events: mpsc::UnboundedReceiver<EmbedWorkerEvent>,
) {
    let mut exit_code = None;
    while let Some(event) = events.recv().await {
        match event {
            EmbedWorkerEvent::Reply(reply) => {
                let Some(client) = client.upgrade() else {
                    return;
                };
                client.on_reply(number, reply);
            }
            EmbedWorkerEvent::Exited(code) => {
                exit_code = code;
                break;
            }
        }
    }
    if let Some(client) = client.upgrade() {
        client.on_exit(number, exit_code);
    }
}

impl Embedder for EmbedClient {
    fn embed(&self, texts: Vec<String>, options: EmbedOptions) -> Later<Embedded> {
        let limit = options
            .timeout_ms
            .map_or(DEFAULT_TIMEOUT, Duration::from_millis);
        self.0.embed(texts, limit, options.is_query, false)
    }

    fn dimensions(&self) -> usize {
        self.0.model.dimensions
    }

    fn model_tag(&self) -> &str {
        self.0.model.model_tag
    }

    fn noise_floor(&self) -> f64 {
        self.0.model.noise_floor
    }
}

impl EmbedWorkerClient for EmbedClient {
    fn embed_in_background(&self, texts: Vec<String>) -> Later<Embedded> {
        self.0.embed(texts, DEFAULT_TIMEOUT, false, true)
    }

    fn set_warm_hold(&self, hold: bool) {
        let mut state = lock(&self.0.state);
        // Letting go of nothing must not start a running wait again: the engine does so on every pass.
        if state.warm_hold == hold {
            return;
        }
        state.warm_hold = hold;
        if hold {
            state.idle_timer = None;
        } else {
            self.0.arm_idle_timer(&mut state);
        }
    }

    fn prewarm(&self) -> Later<()> {
        let readiness = {
            let mut state = lock(&self.0.state);
            if self.0.policy.exhausted() {
                None
            } else {
                self.0.ensure_ready(&mut state)
            }
        };
        Box::pin(async move {
            is_ready(readiness).await;
        })
    }

    fn wait_for_interactive_idle(&self) -> Later<()> {
        let mut state = lock(&self.0.state);
        if state.questions == 0 {
            return Box::pin(std::future::ready(()));
        }
        let (wake, woken) = oneshot::channel();
        state.idle_waiters.push(wake);
        Box::pin(async move {
            let _ = woken.await;
        })
    }

    fn dispose(&self) {
        let mut state = lock(&self.0.state);
        state.is_disposed = true;
        state.idle_timer = None;
        state.fail_pending();
        state.kill_worker();
    }

    fn is_crashed(&self) -> bool {
        self.0.policy.exhausted()
    }

    fn crash_reason(&self) -> Option<String> {
        self.0.policy.last_crash_description()
    }

    fn has_load_failed(&self) -> bool {
        self.0.policy.load_failed()
    }

    fn active_device(&self) -> Option<String> {
        lock(&self.0.state).active_device.clone()
    }
}
