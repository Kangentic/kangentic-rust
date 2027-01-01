//! `worker-spawn-service.ts`: hands every start to the spawn worker, and does without one that keeps dying.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_activity_tracking::background_shell::process_tree::ProcessInfo;
use kangentic_agent_common::process::CliStopMode;
use kangentic_agent_common::shared::child_tree_stop::{ChildTrees, Unpin};
use kangentic_diagnostics::clock::SystemMeasuringClock;
use kangentic_diagnostics::lag::event_loop_lag::{LagMonitor, SpanRelay};
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::node_error::code_of;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::{oneshot, watch};
use tokio::task::AbortHandle;

use super::cli_runs::{PinRun, shutdown_waits_for};
use super::exec::not_run;
use super::service::{LocalSpawnService, SpawnService};
use super::starter::ProgramStarter;
use super::worker::{FromWorker, SpawnWorker, ToWorker, start_worker};
use crate::handled_errors::{EmitEvent, HostHandledErrors};
use crate::protocol::{CliSpawnParams, ExecAnswer, ExecRequest, HandledErrorCode, HostEvent};
use crate::worker_thread::named_spans;

/// After this many deaths of the worker, programs start on the terminal thread.
pub const MAX_WORKER_CRASHES: u32 = 3;

/// How long a pin is held for a `taskkill` that never tells its end.
const PIN_BACKSTOP: Duration = Duration::from_secs(30);

const EXITED: &str = "The pty host spawn worker exited";
const DISPOSED: &str = "The pty host spawn service was disposed";

/// Starts a worker, which tells its news to the sender until it ends.
pub type StartWorker = Box<dyn Fn(UnboundedSender<FromWorker>) -> io::Result<Box<dyn SpawnWorker>>>;

/// What the service works with.
pub struct WorkerSpawnOptions {
    pub emit: EmitEvent,
    pub pin_run: PinRun,
    pub start_worker: StartWorker,
    /// Starts programs on this thread, once the worker is given up.
    pub starter: ProgramStarter,
}

struct Worker {
    handle: Box<dyn SpawnWorker>,
    /// Dropped with the worker, which ends the wait for its answers.
    lost: watch::Sender<()>,
    listening: AbortHandle,
}

/// `WorkerRun`
struct WorkerRun {
    pid: Option<u32>,
    exited: bool,
    /// Asked for before the process was known.
    stop_pending: Option<CliStopMode>,
    outlives_app: bool,
    stop_requested: bool,
}

/// `RunPin`
struct RunPin {
    release: Unpin,
    tree_kill_running: bool,
    backstop: AbortHandle,
}

#[derive(Default)]
struct State {
    worker: Option<Worker>,
    crashes: u32,
    fallback: Option<Rc<LocalSpawnService>>,
    runs: IndexMap<u64, WorkerRun>,
    pins: HashMap<u32, RunPin>,
    disposed: bool,
}

struct Shared {
    options: WorkerSpawnOptions,
    errors: HostHandledErrors,
    trees: ChildTrees,
    /// Never borrowed over a call that can come back here.
    state: RefCell<State>,
}

/// `WorkerSpawnService`. Lives on a tokio `LocalSet`.
pub struct WorkerSpawnService(Rc<Shared>);

impl WorkerSpawnService {
    /// Starts the worker at once.
    #[must_use]
    pub fn new(options: WorkerSpawnOptions) -> Self {
        let service = Self(Rc::new(Shared {
            errors: HostHandledErrors::new(Arc::clone(&options.emit)),
            trees: ChildTrees::new(
                Arc::clone(&options.starter.processes),
                options.starter.platform,
            ),
            state: RefCell::default(),
            options,
        }));
        service.0.ensure_worker();
        service
    }

    /// Over a thread. `on_slow_span` hears of each start there that took long.
    #[must_use]
    pub fn on_a_thread(
        emit: EmitEvent,
        pin_run: PinRun,
        starter: ProgramStarter,
        on_slow_span: Option<SpanRelay>,
    ) -> Self {
        let for_worker = starter.clone();
        Self::new(WorkerSpawnOptions {
            emit,
            pin_run,
            start_worker: Box::new(move |news| {
                let monitor = Arc::new(LagMonitor::new(Arc::new(SystemMeasuringClock::default())));
                monitor.relay_slow_sync_spans(
                    on_slow_span
                        .clone()
                        .map(|relay| named_spans("spawn-worker", relay)),
                );
                start_worker(
                    ProgramStarter {
                        monitor,
                        ..for_worker.clone()
                    },
                    news,
                )
            }),
            starter,
        })
    }

    /// The service on this thread that has the run, when it is not the worker's.
    fn fallback_with(&self, process_id: u64) -> Option<Rc<LocalSpawnService>> {
        let state = self.0.state.borrow();
        let fallback = state.fallback.as_ref()?;
        (!state.runs.contains_key(&process_id)).then(|| Rc::clone(fallback))
    }

    /// Sends a request and waits for its answer, for as long as the worker is there.
    fn ask<T: 'static>(&self, message: impl FnOnce(oneshot::Sender<T>) -> ToWorker) -> Answered<T> {
        let (answer, answered) = oneshot::channel();
        self.0.post(message(answer));
        let state = self.0.state.borrow();
        let mut lost = state.worker.as_ref().map(|worker| worker.lost.subscribe());
        async move {
            let Some(lost) = &mut lost else {
                return None;
            };
            tokio::select! {
                biased;
                answer = answered => answer.ok(),
                _ = lost.changed() => None,
            }
        }
        .boxed_local()
    }
}

type Answered<T> = LocalBoxFuture<'static, Option<T>>;

impl SpawnService for WorkerSpawnService {
    fn exec(&self, request: ExecRequest) -> LocalBoxFuture<'static, ExecAnswer> {
        if !self.0.ensure_worker() {
            return self.0.ensure_fallback().exec(request);
        }
        let request = Box::new(request);
        let answered = self.ask(|answer| ToWorker::Exec { request, answer });
        let shared = Rc::clone(&self.0);
        // It may have run, so it never runs again.
        async move {
            answered.await.unwrap_or_else(|| {
                let disposed = shared.state.borrow().disposed;
                not_run(if disposed { DISPOSED } else { EXITED })
            })
        }
        .boxed_local()
    }

    fn list_processes(&self) -> LocalBoxFuture<'static, Vec<ProcessInfo>> {
        if !self.0.ensure_worker() {
            return self.0.ensure_fallback().list_processes();
        }
        let answered = self.ask(|answer| ToWorker::ListProcesses { answer });
        answered.map(Option::unwrap_or_default).boxed_local()
    }

    fn start_cli(&self, params: CliSpawnParams) {
        if !self.0.ensure_worker() {
            self.0.ensure_fallback().start_cli(params);
            return;
        }
        let run = WorkerRun {
            pid: None,
            exited: false,
            stop_pending: None,
            outlives_app: params.outlives_app == Some(true),
            stop_requested: false,
        };
        self.0
            .state
            .borrow_mut()
            .runs
            .insert(params.process_id, run);
        self.0.post(ToWorker::CliSpawn(Box::new(params)));
    }

    fn write_cli(&self, process_id: u64, data: &str) {
        if let Some(fallback) = self.fallback_with(process_id) {
            fallback.write_cli(process_id, data);
            return;
        }
        let data = data.to_owned();
        self.0.post(ToWorker::CliWrite { process_id, data });
    }

    fn end_cli_input(&self, process_id: u64, data: Option<&str>) {
        if let Some(fallback) = self.fallback_with(process_id) {
            fallback.end_cli_input(process_id, data);
            return;
        }
        let data = data.map(str::to_owned);
        self.0.post(ToWorker::CliEndInput { process_id, data });
    }

    fn stop_cli(&self, process_id: u64, mode: CliStopMode) {
        if let Some(fallback) = self.fallback_with(process_id) {
            fallback.stop_cli(process_id, mode);
            return;
        }
        {
            let mut state = self.0.state.borrow_mut();
            let State { worker, runs, .. } = &mut *state;
            let (Some(_), Some(run)) = (worker, runs.get_mut(&process_id)) else {
                return;
            };
            run.stop_requested = true;
            if run.pid.is_none() && !run.exited {
                run.stop_pending = Some(mode);
                return;
            }
        }
        self.0.send_stop(process_id, mode);
    }

    fn stop_all_cli(&self) {
        let (fallback, stopped) = {
            let state = self.0.state.borrow();
            let stopped = state.runs.iter().filter(|(_, run)| !run.outlives_app);
            let stopped: Vec<u64> = stopped.map(|(process_id, _)| *process_id).collect();
            (state.fallback.clone(), stopped)
        };
        if let Some(fallback) = fallback {
            fallback.stop_all_cli();
        }
        if self.0.state.borrow().worker.is_none() {
            return;
        }
        for process_id in stopped {
            self.0.pin_before_stop(process_id);
        }
        self.0.post(ToWorker::CliStopAll);
    }

    fn live_cli_count(&self) -> usize {
        let state = self.0.state.borrow();
        let is_live = |run: &&WorkerRun| {
            !run.exited && shutdown_waits_for(run.outlives_app, run.stop_requested)
        };
        let here = state
            .fallback
            .as_ref()
            .map_or(0, |fallback| fallback.live_cli_count());
        here + state.runs.values().filter(is_live).count()
    }

    fn dispose(&self) {
        let (worker, pins) = {
            let mut state = self.0.state.borrow_mut();
            state.disposed = true;
            state.runs.clear();
            let pins: Vec<u32> = state.pins.keys().copied().collect();
            (state.worker.take(), pins)
        };
        for pid in pins {
            self.0.release_pin(pid);
        }
        if let Some(worker) = worker {
            worker.listening.abort();
        }
    }
}

impl Shared {
    fn ensure_fallback(&self) -> Rc<LocalSpawnService> {
        let mut state = self.state.borrow_mut();
        let fallback = state.fallback.get_or_insert_with(|| {
            let WorkerSpawnOptions {
                emit,
                pin_run,
                starter,
                ..
            } = &self.options;
            Rc::new(LocalSpawnService::new(
                Arc::clone(emit),
                Arc::clone(pin_run),
                starter.clone(),
            ))
        });
        Rc::clone(fallback)
    }

    /// Whether there is a worker, once it was started when that was still to do.
    fn ensure_worker(self: &Rc<Self>) -> bool {
        {
            let state = self.state.borrow();
            if state.worker.is_some() {
                return true;
            }
            if state.disposed || state.crashes >= MAX_WORKER_CRASHES {
                return false;
            }
        }
        let (sender, news) = unbounded_channel();
        let handle = match (self.options.start_worker)(sender) {
            Ok(handle) => handle,
            Err(error) => {
                self.state.borrow_mut().crashes = MAX_WORKER_CRASHES;
                tracing::warn!(
                    "[pty-host] the spawn worker could not start; child processes start on the terminal \
                     thread: {error}"
                );
                let error = RemoteError::new(error.to_string()).with_code(code_of(&error));
                self.errors
                    .report(HandledErrorCode::SpawnWorkerFallback, &error);
                return false;
            }
        };
        let listening = tokio::task::spawn_local(listen(Rc::downgrade(self), news)).abort_handle();
        self.state.borrow_mut().worker = Some(Worker {
            handle,
            lost: watch::Sender::new(()),
            listening,
        });
        true
    }

    fn post(&self, message: ToWorker) {
        if let Some(worker) = &self.state.borrow().worker {
            worker.handle.post(message);
        }
    }

    fn on_news(self: &Rc<Self>, news: FromWorker) {
        match news {
            FromWorker::CliEvent(event) => {
                self.track_run(&event);
                (self.options.emit)(event);
            }
            FromWorker::CliStarted { process_id, pid } => self.note_pid(process_id, pid),
            FromWorker::TreeKillStarted(pid) => {
                if let Some(pin) = self.state.borrow_mut().pins.get_mut(&pid) {
                    pin.tree_kill_running = true;
                }
            }
            FromWorker::TreeKillEnded(pid) => self.release_pin(pid),
        }
    }

    /// `trackRun(event)`
    fn track_run(self: &Rc<Self>, event: &HostEvent) {
        match event {
            HostEvent::CliSpawned {
                process_id,
                pid: Some(pid),
            } => self.note_pid(*process_id, *pid),
            HostEvent::CliExit { process_id, .. } => {
                if let Some(run) = self.state.borrow_mut().runs.get_mut(process_id) {
                    run.exited = true;
                }
            }
            HostEvent::CliClose { process_id, .. } => {
                let unused_pin = {
                    let mut state = self.state.borrow_mut();
                    let pid = state.runs.shift_remove(process_id).and_then(|run| run.pid);
                    pid.filter(|pid| {
                        state
                            .pins
                            .get(pid)
                            .is_some_and(|pin| !pin.tree_kill_running)
                    })
                };
                if let Some(pid) = unused_pin {
                    self.release_pin(pid);
                }
            }
            _ => {}
        }
    }

    /// `notePid(processId, pid)`, which also sends the stop that waited for it.
    fn note_pid(self: &Rc<Self>, process_id: u64, pid: u32) {
        let pending = {
            let mut state = self.state.borrow_mut();
            let run = state.runs.get_mut(&process_id);
            let Some(run) = run.filter(|run| run.pid.is_none()) else {
                return;
            };
            run.pid = Some(pid);
            run.stop_pending.take()
        };
        if let Some(mode) = pending {
            self.send_stop(process_id, mode);
        }
    }

    fn send_stop(self: &Rc<Self>, process_id: u64, mode: CliStopMode) {
        if mode != CliStopMode::Process {
            self.pin_before_stop(process_id);
        }
        self.post(ToWorker::CliStop { process_id, mode });
    }

    /// `pinBeforeStop(run)`: Windows may give the number of a run that just ended to another process, and the
    /// tree kill that is about to start would take that one.
    fn pin_before_stop(self: &Rc<Self>, process_id: u64) {
        let pid = {
            let state = self.state.borrow();
            let run = state.runs.get(&process_id).filter(|run| !run.exited);
            run.and_then(|run| run.pid)
                .filter(|pid| !state.pins.contains_key(pid))
        };
        let Some(pid) = pid else {
            return;
        };
        let Some(release) = (self.options.pin_run)(pid) else {
            return;
        };
        let shared = Rc::downgrade(self);
        let backstop = tokio::task::spawn_local(async move {
            tokio::time::sleep(PIN_BACKSTOP).await;
            if let Some(shared) = shared.upgrade() {
                shared.release_pin(pid);
            }
        });
        let pin = RunPin {
            release,
            tree_kill_running: false,
            backstop: backstop.abort_handle(),
        };
        self.state.borrow_mut().pins.insert(pid, pin);
    }

    fn release_pin(&self, pid: u32) {
        let pin = self.state.borrow_mut().pins.remove(&pid);
        if let Some(pin) = pin {
            pin.backstop.abort();
            (pin.release)();
        }
    }

    /// `onWorkerExit(worker, exitCode)`. A thread has no exit code. The original's worker ends with 1 after an
    /// error nobody caught.
    fn on_worker_exit(&self) {
        let (crashes, runs, pins) = {
            let mut state = self.state.borrow_mut();
            state.worker = None;
            state.crashes += 1;
            let pins: Vec<u32> = state.pins.keys().copied().collect();
            (state.crashes, std::mem::take(&mut state.runs), pins)
        };
        let is_over = crashes >= MAX_WORKER_CRASHES;
        let next = if is_over {
            "child processes start on the terminal thread from now on"
        } else {
            "it starts again on the next use"
        };
        tracing::warn!("[pty-host] the spawn worker exited (code 1); {next}");
        if is_over {
            let error = RemoteError::named(
                "SpawnWorkerExitedError",
                "The spawn worker exited with code 1",
            );
            self.errors
                .report(HandledErrorCode::SpawnWorkerFallback, &error);
        }
        for pid in pins {
            self.release_pin(pid);
        }
        for (process_id, run) in runs {
            if let Some(pid) = run.pid.filter(|_| !run.exited && !run.outlives_app) {
                self.trees.kill_child_tree_by_pid(pid);
            }
            // The original's error has no name here, which the app reads as one named `Error`.
            (self.options.emit)(HostEvent::CliError {
                process_id,
                error: RemoteError::new(EXITED).into(),
            });
            (self.options.emit)(HostEvent::CliClose {
                process_id,
                code: None,
                signal: None,
            });
        }
    }
}

/// Hears the worker until it ends, which closes its news.
async fn listen(shared: Weak<Shared>, mut news: UnboundedReceiver<FromWorker>) {
    while let Some(told) = news.recv().await {
        let Some(shared) = shared.upgrade() else {
            return;
        };
        shared.on_news(told);
    }
    if let Some(shared) = shared.upgrade() {
        shared.on_worker_exit();
    }
}

#[cfg(test)]
#[path = "worker_service_tests.rs"]
mod tests;
