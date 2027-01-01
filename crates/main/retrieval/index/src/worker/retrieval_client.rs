//! The app's side of the search worker (`retrieval-client.ts`). It starts the process, asks it, and ends one that
//! no longer answers.
//!
//! A worker that hangs may hold the lock every write of the app waits for, so a call without an answer ends the
//! process. There are two exceptions: a worker that copies the write-ahead log holds no such lock, and one that
//! macOS does not run in the background holds none either when a probe says so.
//!
//! A timer that fired late measured the app and not the worker. It is given its time once more, as is one in
//! whose time the system did not run the worker.

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::utility_process::late_timer::{MAIN_TIMER_LATE_MS, late_timer_bucket};
use kangentic_agent_common::utility_process::restart_policy::{
    ProcessAppNapState, UtilityCrashCause, UtilityCrashDetail, UtilityRestartPolicy,
    UtilityRestartPolicyOptions,
};
use kangentic_agent_common::utility_process::stderr_tail::{
    StderrSource, StderrTail, capture_worker_stderr, watchdog_line,
};
use kangentic_analytics::analytics::handled_report::ErrorReports;
use kangentic_analytics::analytics::usage::FirstRunAfterUpdate;
use kangentic_config::outside::Later;
use kangentic_config::platform::AppNapCheckResult;
use kangentic_error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_shared_types::KnowledgeGraphBuildProgress;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::AsyncRead;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::AbortHandle;

use crate::app::Caught;
use crate::store::connection::lock;
use crate::worker::calls::{
    CallError, CallTimeout, RetrievalCalls, RetrievalRequest, WorkerFailure, call, request,
};
use crate::worker::worker_messages::{
    EventMessage, FromWorkerMessage, LogLevel, ReplyMessage, RetrievalEventName, ToWorkerMessage,
};

mod reports;

use reports::WorkerReports;

pub const RETRIEVAL_SERVICE: &str = "kangentic-retrieval";

const MAX_CRASHES: usize = 3;

/// `INTERACTIVE_TIMEOUT_MS`
pub const INTERACTIVE_TIMEOUT: Duration = Duration::from_secs(15);

const CLOSE_PROJECT_TIMEOUT: Duration = Duration::from_secs(3);

/// `READY_TIMEOUT_MS`
pub const READY_TIMEOUT: Duration = Duration::from_secs(30);

/// `CHECKPOINT_HOLD_MAX_MS`: how long a worker may copy the write-ahead log without a word.
pub const CHECKPOINT_HOLD_MAX: Duration = Duration::from_secs(60);

/// `project.close`: lets go of a project's database before its files are deleted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloseProject {
    pub project_id: String,
}
request!(CloseProject, "project.close" => ());

/// `appNap.selfCheck`: starts and ends one activity of the worker's own, on macOS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckWorkerAppNap {}
request!(CheckWorkerAppNap, "appNap.selfCheck" => AppNapCheckResult);

/// What the client's restart policy is made with.
#[must_use]
pub fn retrieval_policy_options() -> UtilityRestartPolicyOptions {
    UtilityRestartPolicyOptions {
        max_crashes: MAX_CRASHES,
        ..UtilityRestartPolicyOptions::new(RETRIEVAL_SERVICE)
    }
}

/// What the client tells the app around it.
#[derive(Debug, Clone, PartialEq)]
pub enum RetrievalEvent {
    /// A worker answers from now on.
    Ready,
    /// It took the place of an earlier one. Comes right after [`Self::Ready`].
    Respawned,
    /// The worker that was ready is gone.
    Down,
    /// A project's map or records changed.
    GraphChanged { project_id: String },
    /// A project's first map got further.
    GraphProgress {
        project_id: String,
        progress: KnowledgeGraphBuildProgress,
    },
}

/// Hears each event, one after the other. It must not wait.
pub type RetrievalListener = Arc<dyn Fn(&RetrievalEvent) + Send + Sync>;

pub trait RetrievalEvents: Send + Sync {
    fn listen(&self, listener: RetrievalListener);
}

/// Starts the search worker. It is asked while no other call of the client can go on, so it must not call the
/// client, nor wait for the process.
pub trait RetrievalWorkerLauncher: Send + Sync {
    /// # Errors
    /// When the system does not start it.
    fn launch(&self) -> io::Result<StartedRetrievalWorker>;
}

pub struct StartedRetrievalWorker {
    pub process: Arc<dyn RetrievalWorkerProcess>,
    /// Ends with [`RetrievalWorkerEvent::Exited`].
    pub events: mpsc::UnboundedReceiver<RetrievalWorkerEvent>,
    /// Explains a crash, and says when the worker's thread was held up.
    pub stderr: Option<Box<dyn AsyncRead + Send + Unpin>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RetrievalWorkerEvent {
    Spawned,
    Message(FromWorkerMessage),
    Exited(Option<i64>),
}

/// The worker's process. Neither call waits.
pub trait RetrievalWorkerProcess: Send + Sync {
    /// A message to a process that is gone is lost. Its exit is what tells.
    fn post(&self, message: ToWorkerMessage);
    fn kill(&self);
}

/// What the client asks of the app around it, and tells it.
pub trait RetrievalApp: Send + Sync {
    /// The app is known not to be in front: the `app_focused` tag of a report is `no`.
    fn is_unfocused(&self) -> bool;
    /// The system may not run the app's processes now (`appMayBeDescheduled` of `pty-host-report.ts`).
    fn may_be_descheduled(&self) -> bool;
    /// macOS slows the worker down (`noteAppNapProcessFailure`).
    fn note_app_nap_failure(&self);
    fn first_run_after_update(&self) -> FirstRunAfterUpdate;
    /// Work that held the worker's thread (`recordRelayedSyncSpan`).
    fn record_sync_span(&self, label: &str, ms: f64);
    /// A long transaction of the worker's, which can explain a write that found the database busy
    /// (`recordRetrievalWriteHold`).
    fn record_write_hold(&self, held_ms: f64);
}

/// Whether another process holds a database the app writes to.
pub type WriteLockProbe = Arc<dyn Fn() -> Result<bool, Caught> + Send + Sync>;

/// What the first worker waits for. None when it may start now.
pub type WaitBeforeWorker = Arc<dyn Fn() -> Option<Later<()>> + Send + Sync>;

pub struct RetrievalClientParts {
    pub launcher: Arc<dyn RetrievalWorkerLauncher>,
    pub wait_before: WaitBeforeWorker,
    /// Made with [`retrieval_policy_options`]. What hears of a crash from it must not call the client.
    pub restart_policy: UtilityRestartPolicy,
    pub clock: Arc<dyn Clock>,
    pub reports: Arc<dyn ErrorReports>,
    pub app: Arc<dyn RetrievalApp>,
    /// Where the databases of the projects are.
    pub projects_dir: String,
    /// Taken out of what the worker printed.
    pub home_directory: String,
    pub platform: Platform,
    pub is_packaged: bool,
    /// Whether a line about a held thread names the copying of the write-ahead log (`isCheckpointHoldLine`).
    pub is_checkpoint_hold_line: fn(&str) -> bool,
}

type Answer = Result<Value, CallError>;

/// A call that waits for the worker to be ready.
struct QueuedCall {
    id: u64,
    method: &'static str,
    params: Value,
    timeout: Option<Duration>,
    answer: oneshot::Sender<Answer>,
    timer: Option<AbortHandle>,
}

struct PendingCall {
    method: &'static str,
    answer: oneshot::Sender<Answer>,
    timer: Option<AbortHandle>,
}

/// What a call's timer has seen so far.
#[derive(Clone, Copy)]
struct CallTimer {
    timeout: Duration,
    /// It was given its time again because the app was held up.
    rearmed: bool,
    /// It was given its time again because the system did not run the worker.
    gap_rearmed: bool,
    late_before_ms: f64,
    not_scheduled_before: usize,
}

struct Worker {
    id: u64,
    process: Arc<dyn RetrievalWorkerProcess>,
    stderr: StderrTail,
    is_ready: bool,
    has_spawned: bool,
    replaces_another: bool,
    /// The lines about a held thread, up to its last message.
    held_lines_at_last_message: usize,
    checkpoint_hold_since: Option<i64>,
    app_nap_state: ProcessAppNapState,
    /// Turns true when the process ended.
    exited: watch::Receiver<bool>,
}

#[derive(Default)]
struct State {
    worker: Option<Worker>,
    last_worker_id: u64,
    queued: Vec<QueuedCall>,
    /// By id, so in the order they were sent.
    pending: BTreeMap<u64, PendingCall>,
    last_call_id: u64,
    is_disposed: bool,
    /// The worker said that it is ready.
    is_up: bool,
    app_nap_held: bool,
    /// The system did not run the last worker, and none was ready since.
    previous_not_scheduled: bool,
    timeouts_left_running: usize,
    /// What the listeners have not heard yet.
    untold: VecDeque<RetrievalEvent>,
    is_telling: bool,
}

struct Inner {
    parts: RetrievalClientParts,
    runtime: Handle,
    reports: WorkerReports,
    state: Mutex<State>,
    listeners: Mutex<Vec<RetrievalListener>>,
    write_lock_probe: Mutex<Option<WriteLockProbe>>,
}

fn unavailable(message: &str) -> CallError {
    CallError::Unavailable(message.to_owned())
}

fn as_ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1_000.0
}

fn stop(timer: Option<AbortHandle>) {
    if let Some(timer) = timer {
        timer.abort();
    }
}

impl State {
    fn current(&mut self, worker_id: u64) -> Option<&mut Worker> {
        self.worker.as_mut().filter(|worker| worker.id == worker_id)
    }

    fn settle(&mut self, call_id: u64, answer: Answer) {
        if let Some(call) = self.pending.remove(&call_id) {
            stop(call.timer);
            // Whoever asked may have stopped waiting.
            let _ = call.answer.send(answer);
        }
    }

    fn fail_queued(&mut self, error: &CallError) {
        for call in std::mem::take(&mut self.queued) {
            stop(call.timer);
            let _ = call.answer.send(Err(error.clone()));
        }
    }

    fn fail_pending(&mut self, error: &CallError) {
        for (_, call) in std::mem::take(&mut self.pending) {
            stop(call.timer);
            let _ = call.answer.send(Err(error.clone()));
        }
    }

    fn mark_down(&mut self) {
        if std::mem::take(&mut self.is_up) {
            self.untold.push_back(RetrievalEvent::Down);
        }
    }

    /// A gap says how the system treats the app, so it counts for the next worker until one is ready.
    fn take_worker(&mut self) -> Option<Worker> {
        let worker = self.worker.take()?;
        self.previous_not_scheduled |= worker.stderr.not_scheduled_lines_seen() > 0;
        Some(worker)
    }

    /// Ends the worker without waiting for its exit, which then counts for nothing.
    fn drop_worker(&mut self, error: &CallError) {
        let worker = self.take_worker();
        self.fail_queued(error);
        self.fail_pending(error);
        self.mark_down();
        if let Some(worker) = worker {
            worker.process.post(ToWorkerMessage::Shutdown);
            worker.process.kill();
        }
    }
}

/// What the timer of a worker that starts has seen so far.
struct StartWait {
    armed_at: i64,
    rearmed: bool,
    gap_rearmed: bool,
    waited_in_background: bool,
    front_budget_given: bool,
    late_before_ms: f64,
    not_scheduled_before_this_start: bool,
}

impl Inner {
    /// Tells the listeners what happened, in order and outside the lock.
    ///
    /// The events are told in turn. What a listener causes while it hears one is told once every listener has
    /// heard that one.
    fn tell(&self) {
        loop {
            let event = {
                let mut state = lock(&self.state);
                if state.is_telling {
                    // Whoever tells now goes on with this one.
                    return;
                }
                let Some(event) = state.untold.pop_front() else {
                    return;
                };
                state.is_telling = true;
                event
            };
            let listeners = lock(&self.listeners).clone();
            for listener in listeners {
                listener(&event);
            }
            lock(&self.state).is_telling = false;
        }
    }

    fn unavailable_reason(&self, state: &State) -> Option<String> {
        if state.is_disposed {
            return Some("The retrieval worker was shut down".to_owned());
        }
        let policy = &self.parts.restart_policy;
        if policy.may_spawn() {
            return None;
        }
        Some(policy.last_crash_description().map_or_else(
            || "The retrieval worker is restarting".to_owned(),
            |crash| format!("The retrieval worker stopped ({crash})"),
        ))
    }

    fn record_crash(
        &self,
        exit_code: Option<i64>,
        stderr: Option<StderrTail>,
        detail: UtilityCrashDetail,
    ) {
        // The report waits for the last of the worker's stderr on a task.
        let _runtime = self.runtime.enter();
        let stderr = stderr.map(|tail| Arc::new(tail) as Arc<dyn StderrSource>);
        self.parts
            .restart_policy
            .record_crash(exit_code, stderr, Some(detail));
    }

    /// Whether there is a worker, started now if need be.
    fn ensure_started(self: &Arc<Self>, state: &mut State) -> bool {
        if state.worker.is_some() {
            return true;
        }
        if state.is_disposed || !self.parts.restart_policy.may_spawn() {
            return false;
        }
        // Counted from the first try: whoever waits for the next worker may have been refused by this one.
        let replaces_another = state.last_worker_id > 0;
        state.last_worker_id += 1;
        let started = match self.parts.launcher.launch() {
            Ok(started) => started,
            Err(error) => {
                tracing::warn!("[retrieval] retrieval worker fork failed: {error}");
                self.record_crash(
                    None,
                    None,
                    UtilityCrashDetail::new(UtilityCrashCause::ForkFailed),
                );
                return false;
            }
        };
        let stderr = StderrTail::new(&self.parts.home_directory, self.parts.platform);
        {
            let _runtime = self.runtime.enter();
            capture_worker_stderr(started.stderr, &stderr, !self.parts.is_packaged);
        }
        let (has_exited, exited) = watch::channel(false);
        let id = state.last_worker_id;
        let wait = StartWait {
            armed_at: self.parts.clock.now_ms(),
            rearmed: false,
            gap_rearmed: false,
            waited_in_background: false,
            front_budget_given: false,
            late_before_ms: 0.0,
            not_scheduled_before_this_start: state.previous_not_scheduled,
        };
        started.process.post(ToWorkerMessage::Init {
            projects_dir: self.parts.projects_dir.clone(),
            app_nap_held: state.app_nap_held,
        });
        state.worker = Some(Worker {
            id,
            process: started.process,
            stderr,
            is_ready: false,
            has_spawned: false,
            replaces_another,
            held_lines_at_last_message: 0,
            checkpoint_hold_since: None,
            app_nap_state: ProcessAppNapState::Unreported,
            exited,
        });
        self.runtime
            .spawn(Arc::clone(self).follow(id, started.events, has_exited, wait));
        true
    }

    /// Hears one worker until its end, and gives it its time to start.
    async fn follow(
        self: Arc<Self>,
        worker_id: u64,
        mut events: mpsc::UnboundedReceiver<RetrievalWorkerEvent>,
        has_exited: watch::Sender<bool>,
        mut wait: StartWait,
    ) {
        let mut timer = Some(Box::pin(tokio::time::sleep(READY_TIMEOUT)));
        loop {
            tokio::select! {
                // What it said comes first, so a worker that is ready at the last moment is not late.
                biased;
                event = events.recv() => match event {
                    Some(RetrievalWorkerEvent::Spawned) => {
                        if let Some(worker) = lock(&self.state).current(worker_id) {
                            worker.has_spawned = true;
                        }
                    }
                    Some(RetrievalWorkerEvent::Message(message)) => {
                        self.on_message(worker_id, message);
                        self.tell();
                    }
                    Some(RetrievalWorkerEvent::Exited(code)) => {
                        return self.on_exit(worker_id, code, &has_exited);
                    }
                    None => return self.on_exit(worker_id, None, &has_exited),
                },
                () = async {
                    match &mut timer {
                        Some(timer) => timer.await,
                        None => std::future::pending().await,
                    }
                } => {
                    timer = self.on_ready_timer(worker_id, &mut wait).then(|| {
                        wait.armed_at = self.parts.clock.now_ms();
                        Box::pin(tokio::time::sleep(READY_TIMEOUT))
                    });
                    self.tell();
                }
            }
        }
    }

    /// Whether to give the worker its time again.
    fn on_ready_timer(&self, worker_id: u64, wait: &mut StartWait) -> bool {
        let waited = lock(&self.state)
            .current(worker_id)
            .filter(|worker| !worker.is_ready)
            .map(|worker| worker.stderr.clone());
        let Some(stderr) = waited else {
            return false;
        };
        let late_ms = self.late_ms(wait.armed_at, READY_TIMEOUT);
        if late_ms > MAIN_TIMER_LATE_MS && !wait.rearmed {
            wait.rearmed = true;
            wait.late_before_ms = late_ms;
            tracing::info!(
                "[retrieval] the retrieval worker's ready timer fired {} s late; main's loop did not run, waiting again",
                (late_ms / 1_000.0).round()
            );
            return true;
        }
        let not_scheduled = stderr.not_scheduled_lines_seen() > 0;
        // A worker that has not run its first task cannot say so itself. The one before it did.
        let left_unrun = (not_scheduled || wait.not_scheduled_before_this_start)
            && self.parts.app.may_be_descheduled();
        if left_unrun {
            if !wait.waited_in_background {
                tracing::info!(
                    "[retrieval] the retrieval worker has not started, in the background with the OS not running it; waiting until the app is in front"
                );
            }
            wait.waited_in_background = true;
            wait.front_budget_given = false;
            wait.late_before_ms = wait.late_before_ms.max(late_ms);
            return true;
        }
        if wait.waited_in_background && !wait.front_budget_given {
            wait.front_budget_given = true;
            wait.gap_rearmed = true;
            tracing::info!(
                "[retrieval] the app is in front and the retrieval worker has not started; waiting one more budget"
            );
            wait.late_before_ms = wait.late_before_ms.max(late_ms);
            return true;
        }
        if not_scheduled && !wait.gap_rearmed {
            wait.gap_rearmed = true;
            tracing::info!(
                "[retrieval] the retrieval worker was not scheduled during its start; waiting again"
            );
            wait.late_before_ms = wait.late_before_ms.max(late_ms);
            return true;
        }
        let mut state = lock(&self.state);
        let Some(worker) = state.current(worker_id) else {
            return false;
        };
        tracing::warn!("[retrieval] the retrieval worker did not start in time; restarting it");
        let detail = UtilityCrashDetail {
            spawned: Some(worker.has_spawned),
            ready_timer_late: Some(late_timer_bucket(late_ms.max(wait.late_before_ms))),
            worker_not_scheduled: Some(not_scheduled),
            app_nap_activity: Some(worker.app_nap_state),
            ..UtilityCrashDetail::new(UtilityCrashCause::ReadyTimeout)
        };
        self.record_crash(None, Some(stderr), detail);
        state.drop_worker(&unavailable("The retrieval worker did not start in time"));
        false
    }

    /// How much later than asked a timer fired.
    fn late_ms(&self, armed_at: i64, timeout: Duration) -> f64 {
        #[expect(
            clippy::cast_precision_loss,
            reason = "the time since a timer started is far below 2^53 ms"
        )]
        let waited = (self.parts.clock.now_ms() - armed_at) as f64;
        (waited - as_ms(timeout)).max(0.0)
    }

    fn on_message(self: &Arc<Self>, worker_id: u64, message: FromWorkerMessage) {
        let mut state = lock(&self.state);
        let Some(worker) = state.current(worker_id) else {
            return;
        };
        // It answers, so whatever held it is over.
        worker.held_lines_at_last_message = worker.stderr.watchdog_line_count();
        worker.checkpoint_hold_since = None;
        match message {
            FromWorkerMessage::Ready => {
                worker.is_ready = true;
                let replaces_another = worker.replaces_another;
                state.previous_not_scheduled = false;
                state.is_up = true;
                // In the original a call with a time limit waits one step longer, so the others go first.
                let mut queued = std::mem::take(&mut state.queued);
                queued.sort_by_key(|call| call.timeout.is_some());
                for call in queued {
                    stop(call.timer);
                    self.post(
                        &mut state,
                        call.method,
                        call.params,
                        call.timeout,
                        call.answer,
                    );
                }
                state.untold.push_back(RetrievalEvent::Ready);
                if replaces_another {
                    state.untold.push_back(RetrievalEvent::Respawned);
                }
            }
            FromWorkerMessage::Reply(reply) => {
                let method = state.pending.get(&reply.id).map(|call| call.method);
                let db_file_exists = reply.db_file_exists;
                let (id, answer) = answer_of(reply);
                let failure = answer.as_ref().err().cloned();
                state.settle(id, answer.map_err(CallError::Failed));
                drop(state);
                if let (Some(failure), Some(method)) = (failure, method) {
                    self.reports.failed_call(method, &failure, db_file_exists);
                }
            }
            FromWorkerMessage::HandledError(relayed) => {
                drop(state);
                self.reports.relayed(&relayed);
            }
            FromWorkerMessage::AppNapState { state: told } => {
                if let Some(told) = told {
                    worker.app_nap_state = told;
                }
            }
            FromWorkerMessage::Event(EventMessage {
                event,
                project_id,
                progress,
            }) => match (event, progress) {
                (RetrievalEventName::GraphChanged, _) => {
                    state
                        .untold
                        .push_back(RetrievalEvent::GraphChanged { project_id });
                }
                (RetrievalEventName::GraphProgress, Some(progress)) => {
                    let event = RetrievalEvent::GraphProgress {
                        project_id,
                        progress,
                    };
                    state.untold.push_back(event);
                }
                (RetrievalEventName::GraphProgress, None) => {}
            },
            FromWorkerMessage::SlowSpan { label, ms } => {
                drop(state);
                self.parts
                    .app
                    .record_sync_span(&format!("worker:{label}"), ms);
            }
            FromWorkerMessage::WriteHold { held_ms } => {
                drop(state);
                self.parts.app.record_write_hold(held_ms);
            }
            FromWorkerMessage::Log { level, text } => {
                drop(state);
                self.log(level, &text);
            }
        }
    }

    fn log(&self, level: LogLevel, text: &str) {
        match level {
            LogLevel::Log | LogLevel::Info => tracing::info!("[retrieval-worker] {text}"),
            LogLevel::Warn => tracing::warn!("[retrieval-worker] {text}"),
            // In a development build its stderr is printed already.
            LogLevel::Error if !self.parts.is_packaged => {}
            LogLevel::Error => tracing::error!("[retrieval-worker] {text}"),
        }
    }

    fn on_exit(&self, worker_id: u64, code: Option<i64>, has_exited: &watch::Sender<bool>) {
        let mut state = lock(&self.state);
        if state.current(worker_id).is_some()
            && let Some(worker) = state.take_worker()
        {
            // Counted before anyone hears of it, so that nobody asks again too soon.
            if !state.is_disposed {
                let detail = UtilityCrashDetail {
                    app_nap_activity: Some(worker.app_nap_state),
                    ..UtilityCrashDetail::new(UtilityCrashCause::Exit)
                };
                self.record_crash(code, Some(worker.stderr), detail);
            }
            state.fail_queued(&unavailable(
                "The retrieval worker exited before it was ready",
            ));
            state.fail_pending(&unavailable("The retrieval worker exited"));
            state.mark_down();
        }
        drop(state);
        has_exited.send_replace(true);
        self.tell();
    }

    /// Asks the worker that is there. It gets the call now, or once it is ready.
    fn ask(
        self: &Arc<Self>,
        state: &mut State,
        method: &'static str,
        params: Value,
        timeout: CallTimeout,
    ) -> Later<Answer> {
        let timeout = match timeout {
            CallTimeout::Interactive => Some(INTERACTIVE_TIMEOUT),
            CallTimeout::After(timeout) => Some(timeout),
            CallTimeout::Never => None,
        };
        let (sender, answer) = oneshot::channel();
        if state.worker.as_ref().is_some_and(|worker| worker.is_ready) {
            self.post(state, method, params, timeout, sender);
        } else {
            self.queue(state, method, params, timeout, sender);
        }
        Box::pin(async move {
            answer
                .await
                .unwrap_or_else(|_| Err(unavailable("The retrieval worker exited")))
        })
    }

    /// Keeps a call until the worker is ready, or until its time is up.
    fn queue(
        self: &Arc<Self>,
        state: &mut State,
        method: &'static str,
        params: Value,
        timeout: Option<Duration>,
        answer: oneshot::Sender<Answer>,
    ) {
        state.last_call_id += 1;
        let id = state.last_call_id;
        let timer = timeout.map(|timeout| {
            let inner = Arc::clone(self);
            let task = self.runtime.spawn(async move {
                tokio::time::sleep(timeout).await;
                let mut state = lock(&inner.state);
                if let Some(index) = state.queued.iter().position(|call| call.id == id) {
                    let call = state.queued.remove(index);
                    let _ = call
                        .answer
                        .send(Err(unavailable("The retrieval worker has not started")));
                }
            });
            task.abort_handle()
        });
        state.queued.push(QueuedCall {
            id,
            method,
            params,
            timeout,
            answer,
            timer,
        });
    }

    /// Sends a call to the worker, which is ready.
    fn post(
        self: &Arc<Self>,
        state: &mut State,
        method: &'static str,
        params: Value,
        timeout: Option<Duration>,
        answer: oneshot::Sender<Answer>,
    ) {
        state.last_call_id += 1;
        let id = state.last_call_id;
        let Some(worker) = &state.worker else {
            let _ = answer.send(Err(unavailable("The retrieval worker exited")));
            return;
        };
        let timer = timeout.map(|timeout| {
            let timer = CallTimer {
                timeout,
                rearmed: false,
                gap_rearmed: false,
                late_before_ms: 0.0,
                not_scheduled_before: worker.stderr.not_scheduled_lines_seen(),
            };
            self.arm(worker.id, id, timer)
        });
        worker.process.post(ToWorkerMessage::Request {
            id,
            method: method.to_owned(),
            params,
        });
        state.pending.insert(
            id,
            PendingCall {
                method,
                answer,
                timer,
            },
        );
    }

    fn arm(self: &Arc<Self>, worker_id: u64, call_id: u64, timer: CallTimer) -> AbortHandle {
        let inner = Arc::clone(self);
        let armed_at = self.parts.clock.now_ms();
        let task = self.runtime.spawn(async move {
            tokio::time::sleep(timer.timeout).await;
            let late_ms = inner.late_ms(armed_at, timer.timeout);
            inner.on_timeout(worker_id, call_id, timer, late_ms);
            inner.tell();
        });
        task.abort_handle()
    }

    fn on_timeout(self: &Arc<Self>, worker_id: u64, call_id: u64, timer: CallTimer, late_ms: f64) {
        let (method, app_nap_state) = {
            let mut state = lock(&self.state);
            let Some(app_nap_state) = state.current(worker_id).map(|worker| worker.app_nap_state)
            else {
                return;
            };
            let Some(method) = state.pending.get(&call_id).map(|call| call.method) else {
                return;
            };
            if late_ms > MAIN_TIMER_LATE_MS && !timer.rearmed {
                tracing::info!(
                    "[retrieval] {method}'s timer fired {} s late; main's loop did not run, waiting again",
                    (late_ms / 1_000.0).round()
                );
                let timer = CallTimer {
                    rearmed: true,
                    late_before_ms: timer.late_before_ms.max(late_ms),
                    ..timer
                };
                self.arm_again(&mut state, worker_id, call_id, timer);
                return;
            }
            (method, app_nap_state)
        };
        // Asked outside the lock, because the probe reads the databases.
        let is_only_behind = app_nap_state == ProcessAppNapState::Held
            && self.parts.app.is_unfocused()
            && !self.is_write_lock_held();
        let mut state = lock(&self.state);
        let Some(not_scheduled) = state.current(worker_id).map(|worker| {
            // Lines from before the call say nothing of it.
            worker.stderr.not_scheduled_lines_seen() > timer.not_scheduled_before
        }) else {
            return;
        };
        if !state.pending.contains_key(&call_id) {
            return;
        }
        if is_only_behind {
            state.timeouts_left_running += 1;
            tracing::info!(
                "[retrieval] {method} did not answer in time with the app in the background; the retrieval worker holds no write lock, left running ({} this run)",
                state.timeouts_left_running
            );
            state.settle(call_id, Err(unavailable("The retrieval worker is behind")));
            return;
        }
        if not_scheduled && !timer.gap_rearmed {
            tracing::info!(
                "[retrieval] the retrieval worker was not scheduled while {method} waited; waiting again"
            );
            let timer = CallTimer {
                gap_rearmed: true,
                late_before_ms: timer.late_before_ms.max(late_ms),
                ..timer
            };
            self.arm_again(&mut state, worker_id, call_id, timer);
            return;
        }
        if self.is_held_in_checkpoint(&mut state) {
            tracing::warn!(
                "[retrieval] {method} did not answer in time; the retrieval worker is checkpointing, left running"
            );
            state.settle(
                call_id,
                Err(unavailable("The retrieval worker is checkpointing")),
            );
            return;
        }
        tracing::warn!(
            "[retrieval] {method} did not answer in time; restarting the retrieval worker"
        );
        let others = state.pending.iter().filter(|(id, _)| **id != call_id);
        let detail = UtilityCrashDetail {
            method: Some(method.to_owned()),
            pending_methods: others.map(|(_, call)| call.method.to_owned()).collect(),
            request_timer_late: Some(late_timer_bucket(late_ms.max(timer.late_before_ms))),
            worker_not_scheduled: Some(not_scheduled),
            app_nap_activity: Some(app_nap_state),
            ..UtilityCrashDetail::new(UtilityCrashCause::RequestTimeout)
        };
        let stderr = state.worker.as_ref().map(|worker| worker.stderr.clone());
        self.record_crash(None, stderr, detail);
        state.drop_worker(&CallError::Unavailable(format!(
            "The retrieval worker did not answer {method} in time"
        )));
    }

    fn arm_again(
        self: &Arc<Self>,
        state: &mut State,
        worker_id: u64,
        call_id: u64,
        timer: CallTimer,
    ) {
        let armed = self.arm(worker_id, call_id, timer);
        if let Some(call) = state.pending.get_mut(&call_id) {
            call.timer = Some(armed);
        }
    }

    /// Without an answer it counts as held.
    fn is_write_lock_held(&self) -> bool {
        let Some(probe) = lock(&self.write_lock_probe).clone() else {
            return true;
        };
        probe().unwrap_or_else(|error| {
            self.reports.failed_write_lock_probe(*error);
            true
        })
    }

    /// Whether the worker is copying the write-ahead log, and not for too long yet.
    fn is_held_in_checkpoint(&self, state: &mut State) -> bool {
        let Some(worker) = &mut state.worker else {
            return false;
        };
        if worker.stderr.watchdog_line_count() <= worker.held_lines_at_last_message {
            return false;
        }
        let printed = worker.stderr.snapshot();
        if !watchdog_line(&printed).is_some_and(self.parts.is_checkpoint_hold_line) {
            return false;
        }
        let since = *worker
            .checkpoint_hold_since
            .get_or_insert_with(|| self.parts.clock.now_ms());
        self.late_ms(since, Duration::ZERO) < as_ms(CHECKPOINT_HOLD_MAX)
    }
}

fn answer_of(reply: ReplyMessage) -> (u64, Result<Value, WorkerFailure>) {
    let answer = if reply.ok {
        Ok(reply.result)
    } else {
        Err(WorkerFailure {
            message: reply.error.unwrap_or_default(),
            name: reply.error_name,
            code: reply.error_code,
        })
    };
    (reply.id, answer)
}

/// `RetrievalClient`. A clone is the same client, and the app has one.
#[derive(Clone)]
pub struct RetrievalClient(Arc<Inner>);

impl RetrievalClient {
    /// The timers run on `runtime`. No worker is started before the first call.
    #[must_use]
    pub fn new(parts: RetrievalClientParts, runtime: Handle) -> Self {
        let reports = WorkerReports::new(Arc::clone(&parts.reports), Arc::clone(&parts.app));
        Self(Arc::new(Inner {
            parts,
            runtime,
            reports,
            state: Mutex::default(),
            listeners: Mutex::default(),
            write_lock_probe: Mutex::default(),
        }))
    }

    #[must_use]
    pub fn is_running(&self) -> bool {
        lock(&self.0.state).worker.is_some()
    }

    /// Whether the app keeps macOS from slowing it down. The worker does the same.
    pub fn set_app_nap_held(&self, held: bool) {
        let mut state = lock(&self.0.state);
        if std::mem::replace(&mut state.app_nap_held, held) == held {
            return;
        }
        if let Some(worker) = &state.worker {
            worker.process.post(ToWorkerMessage::AppNapHeld { held });
        }
    }

    /// Without one, a worker that does not answer in the background is ended too.
    pub fn set_write_lock_probe(&self, probe: Option<WriteLockProbe>) {
        *lock(&self.0.write_lock_probe) = probe;
    }

    /// Makes the worker let go of a project's database, before its files are deleted. Starts none for that. One
    /// that does not let go is ended, and this waits until it is gone.
    pub async fn close_project(&self, project_id: &str) {
        let params = json!({ "projectId": project_id });
        let (worker_id, mut exited, closed) = {
            let mut state = lock(&self.0.state);
            let Some(worker) = &state.worker else {
                return;
            };
            let (worker_id, exited) = (worker.id, worker.exited.clone());
            let timeout = CallTimeout::After(CLOSE_PROJECT_TIMEOUT);
            let closed = self
                .0
                .ask(&mut state, CloseProject::METHOD, params, timeout);
            (worker_id, exited, closed)
        };
        let Err(error) = closed.await else {
            return;
        };
        tracing::warn!(
            "[retrieval] the worker did not close project {project_id}; shutting it down: {error}"
        );
        if *exited.borrow() {
            return;
        }
        {
            let mut state = lock(&self.0.state);
            if state.current(worker_id).is_some() {
                state.drop_worker(&unavailable(
                    "The retrieval worker was restarted to release a project",
                ));
            }
        }
        self.0.tell();
        // One that does not end in time is left to the system.
        let _ = tokio::time::timeout(
            CLOSE_PROJECT_TIMEOUT,
            exited.wait_for(|has_exited| *has_exited),
        )
        .await;
    }

    /// `requestRetrievalWorkerAppNapCheck`. None when the worker is not there.
    ///
    /// # Errors
    /// When the worker could not check.
    #[must_use]
    pub fn check_app_nap(
        &self,
        timeout: Duration,
    ) -> Later<Result<Option<AppNapCheckResult>, CaughtError>> {
        let client = self.clone();
        Box::pin(async move {
            match call(&client, &CheckWorkerAppNap {}, CallTimeout::After(timeout)).await {
                Ok(result) => Ok(Some(result)),
                Err(CallError::Unavailable(_)) => Ok(None),
                Err(CallError::Failed(failure)) => Err(CaughtError {
                    name: Some(failure.name.unwrap_or_else(|| "Error".to_owned())),
                    message: failure.message,
                    code: failure.code.map(ErrorCode::Text),
                    ..CaughtError::default()
                }),
            }
        })
    }

    /// Ends the worker for good, without waiting. For the end of the app.
    pub fn dispose(&self) {
        {
            let mut state = lock(&self.0.state);
            state.is_disposed = true;
            state.drop_worker(&unavailable("The retrieval worker was shut down"));
        }
        self.0.tell();
    }
}

impl RetrievalEvents for RetrievalClient {
    fn listen(&self, listener: RetrievalListener) {
        lock(&self.0.listeners).push(listener);
    }
}

impl RetrievalCalls for RetrievalClient {
    /// The request is on its way when this returns, whether or not anyone waits for the answer.
    fn send(&self, method: &'static str, params: Value, timeout: CallTimeout) -> Later<Answer> {
        if let Some(wait) = (self.0.parts.wait_before)() {
            let client = self.clone();
            let asked = self.0.runtime.spawn(async move {
                wait.await;
                client.send_now(method, params, timeout).await
            });
            let ended = |_| Err(unavailable("The retrieval worker was shut down"));
            return Box::pin(async move { asked.await.unwrap_or_else(ended) });
        }
        self.send_now(method, params, timeout)
    }

    fn notify_running(&self, method: &'static str, params: Value) {
        let mut state = lock(&self.0.state);
        if state.worker.is_some() {
            drop(
                self.0
                    .ask(&mut state, method, params, CallTimeout::Interactive),
            );
        }
    }

    fn unavailable_reason(&self) -> Option<String> {
        let state = lock(&self.0.state);
        self.0.unavailable_reason(&state)
    }
}

impl RetrievalClient {
    fn send_now(&self, method: &'static str, params: Value, timeout: CallTimeout) -> Later<Answer> {
        let mut state = lock(&self.0.state);
        if !self.0.ensure_started(&mut state) {
            let reason = self.0.unavailable_reason(&state);
            let error = unavailable(
                reason
                    .as_deref()
                    .unwrap_or("The retrieval worker is unavailable"),
            );
            return Box::pin(std::future::ready(Err(error)));
        }
        self.0.ask(&mut state, method, params, timeout)
    }
}
