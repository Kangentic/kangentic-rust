//! `utility-pty-host-transport.ts`: keeps the host running in a process of its own, and talks with it.
//!
//! It starts the host, starts it again when it ends, and puts the terminals into the app itself when that does not
//! work out. A request that gets no answer fails. A host that stops answering is reported once per run.

mod deliveries;
mod heartbeat;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::shared::child_tree_stop::ChildTrees;
use kangentic_agent_common::telemetry::Telemetry;
use kangentic_agent_common::utility_process::late_timer::MAIN_TIMER_LATE_MS;
use kangentic_agent_common::utility_process::restart_policy::{
    ProcessAppNapState, UtilityCrashCause, UtilityCrashDetail, UtilityCrashRun,
    UtilityRestartPolicy, UtilityRestartPolicyOptions,
};
use kangentic_agent_common::utility_process::stderr_tail::{StderrSource, StderrTail};
use kangentic_core_link::LinkError;
use kangentic_diagnostics::lag::event_loop_lag::LagMonitor;
use kangentic_diagnostics::memory::descriptor_table::DescriptorTable;
use kangentic_remote_link::Later;
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::link::remote_link::Answer;
use tokio::runtime::Handle;
use tokio::task::AbortHandle;
use tokio::time::{Instant, sleep};

use self::deliveries::Deliveries;
use self::heartbeat::{Beat, EndedStall, Holds, seconds};
use crate::client::transport::{
    HearEvent, HostLifecycle, HostTransport, LateEnd, OnLate, RequestOptions, TakeAnswer,
};
use crate::host_link::handover::{LastNumbers, LeaveHost};
use crate::lock;
use crate::protocol::{
    FromHost, HostCommand, HostEvent, HostInit, HostMethod, HostRequest, LogLevel, ToHost,
};
use crate::report::PtyHostReports;
use crate::request_errors::{ExecQueue, HostRequestError, TimeoutFacts};

const SERVICE_NAME: &str = "kangentic-pty-host";
const MAX_CRASHES: usize = 5;
const RESTART_BACKOFF_MS: [i64; 4] = [0, 1_000, 5_000, 15_000];
/// How often it is asked whether the host may start again.
const RESTART_POLL: Duration = Duration::from_millis(250);
const REQUEST_TIMEOUT: Duration = Duration::from_millis(15_000);
/// How many requests that timed out are kept for an answer that comes after all.
const MAX_LATE_RESULTS: usize = 64;

/// What a host does on its own.
#[derive(Debug)]
pub enum HostNews {
    Message(FromHost),
    /// With its exit code, when that is known.
    Exited(Option<i64>),
}

/// Hears a host, from any thread but the one that is starting it or posting to it.
pub type HearHost = Box<dyn Fn(HostNews) + Send + Sync>;

/// Starts the host. `utilityProcess.fork` in the original.
pub trait HostLauncher: Send + Sync {
    /// `stderr` gets what the host writes there. `hear` is not called before this returns.
    ///
    /// # Errors
    /// When the host did not start.
    fn start(&self, stderr: &StderrTail, hear: HearHost) -> io::Result<Arc<dyn HostProcess>>;
}

/// A host that was started.
pub trait HostProcess: Send + Sync {
    fn pid(&self) -> Option<u32>;

    /// Hands the message over and does not wait for it.
    ///
    /// # Errors
    /// When the host takes no messages any more.
    fn post(&self, message: ToHost) -> io::Result<()>;

    fn kill(&self);

    /// Leaves the agents to the next app. Said after all that was posted before, and nothing is posted until it is
    /// answered. A host that cannot wait answers with an error.
    fn leave(&self, _left: LeaveHost) -> Leaving {
        Box::pin(async { Err(LinkError::ConnectionLost) })
    }
}

/// The answer to [`HostProcess::leave`].
pub type Leaving = Later<Result<(), LinkError>>;

/// Puts the terminals into the app itself.
pub type StartFallback = Box<dyn Fn() -> io::Result<Arc<dyn HostTransport>> + Send + Sync>;

/// What the transport needs of the app. None of it may call the transport back.
pub struct TransportParts {
    pub launcher: Arc<dyn HostLauncher>,
    pub init: HostInit,
    pub clock: Arc<dyn Clock>,
    pub reports: Arc<PtyHostReports>,
    pub monitor: Arc<LagMonitor>,
    pub descriptors: Arc<DescriptorTable>,
    pub trees: ChildTrees,
    pub telemetry: Arc<dyn Telemetry>,
    pub crash_run: Arc<UtilityCrashRun>,
    /// Taken out of what the host writes to its stderr.
    pub home_directory: String,
    pub platform: Platform,
    pub is_packaged: bool,
    /// Where a stall that is still open at quit is written to.
    pub stall_at_quit_file: Option<PathBuf>,
    /// Whether an agent works. A stall counts as one with an agent at work when nothing can say.
    pub is_agent_working: Option<Box<dyn Fn() -> bool + Send + Sync>>,
    pub start_fallback: Option<StartFallback>,
    /// `sessionManagerReporter`, for a heartbeat the host answered with an error.
    pub report_ping_failure: Box<dyn Fn(&RemoteError) + Send + Sync>,
}

/// A timer that ends with its value. A timer that has already fired has to look whether its number still counts.
struct Timer {
    number: u64,
    task: AbortHandle,
}

impl Drop for Timer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

struct Child {
    /// Counts the hosts of this run.
    run: u64,
    process: Arc<dyn HostProcess>,
    stderr: Arc<StderrTail>,
}

/// `PendingRequest`
struct Pending {
    method: HostMethod,
    budget: Duration,
    take: TakeAnswer,
    on_late: Option<OnLate>,
    timer: Timer,
    due: Instant,
    is_guarded: bool,
    was_rearmed: bool,
    late_before_rearm_ms: i64,
    stderr: Option<Arc<StderrTail>>,
    /// How many held lines the host had written when the request went out.
    held_lines_before: usize,
    execs_at_send: usize,
}

#[derive(Default)]
struct State {
    child: Option<Child>,
    runs: u64,
    /// By number, which is the order they were sent in.
    pending: BTreeMap<u64, Pending>,
    /// With when their time ran out. Of several at one moment, tokio may wake any first.
    late: BTreeMap<u64, (Instant, OnLate)>,
    requests: u64,
    /// What waits for the next host.
    queued: Vec<ToHost>,
    timers: u64,
    restart: Option<Timer>,
    heartbeat: Option<Timer>,
    beat: Option<Beat>,
    settling: Option<Arc<EndedStall>>,
    holds: Holds,
    /// What the host said last about its hold on App Nap.
    host_app_nap: Option<ProcessAppNapState>,
    listener: Option<HearEvent>,
    lifecycle: Option<Arc<dyn HostLifecycle>>,
    fallback: Option<Arc<dyn HostTransport>>,
    is_shutting_down: bool,
    /// No host starts before [`UtilityHostTransport::start`] is called.
    is_held: bool,
    /// The host is asked to keep the agents for the next app. Until it has answered, nothing else is said to it.
    is_leaving: bool,
    had_host: bool,
    lost_since_ready: bool,
    /// How many hosts ended that should have run on.
    losses: u64,
}

impl State {
    fn stderr(&self) -> Option<&Arc<StderrTail>> {
        self.child.as_ref().map(|child| &child.stderr)
    }

    /// `execsWaiting()`
    fn execs_waiting(&self) -> usize {
        let pending = self.pending.values();
        pending
            .filter(|pending| pending.method == HostMethod::Exec)
            .count()
    }
}

/// `UtilityPtyHostTransport`
pub struct UtilityHostTransport {
    parts: TransportParts,
    policy: UtilityRestartPolicy,
    runtime: Handle,
    this: Weak<Self>,
    state: Mutex<State>,
    deliveries: Deliveries,
}

fn millis(duration: Duration) -> i64 {
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}

impl UtilityHostTransport {
    /// Its timers run on `runtime`. The host starts with [`Self::start`], or with the first thing it is told.
    #[must_use]
    pub fn new(parts: TransportParts, runtime: Handle) -> Arc<Self> {
        let options = UtilityRestartPolicyOptions {
            max_crashes: MAX_CRASHES,
            backoff_ms: RESTART_BACKOFF_MS.to_vec(),
            clock: Arc::clone(&parts.clock),
            report_first_crash: true,
            ..UtilityRestartPolicyOptions::new(SERVICE_NAME)
        };
        let (telemetry, crash_run) = (Arc::clone(&parts.telemetry), Arc::clone(&parts.crash_run));
        Arc::new_cyclic(|this| Self {
            parts,
            policy: UtilityRestartPolicy::new(options, telemetry, crash_run),
            runtime,
            this: Weak::clone(this),
            state: Mutex::default(),
            deliveries: Deliveries::default(),
        })
    }

    /// Goes on with the numbers of the app before this one. Call it before anything is asked.
    pub fn count_from(&self, last: LastNumbers) {
        lock(&self.state).requests = last.request_id;
    }

    /// What the host is told waits until [`Self::start`], because its program is still being made. Otherwise the first page
    /// that says what it shows would start it.
    pub fn hold(&self) {
        lock(&self.state).is_held = true;
    }

    /// `start()`
    pub fn start(&self) {
        self.change(|state| {
            state.is_held = false;
            self.ensure_child(state);
        });
    }

    /// Works on the state, then tells what came of it.
    fn change<T>(&self, work: impl FnOnce(&mut State) -> T) -> T {
        let result = work(&mut lock(&self.state));
        self.deliveries.deliver();
        result
    }

    fn is_shutting_down(&self) -> bool {
        lock(&self.state).is_shutting_down
    }

    fn after(
        &self,
        state: &mut State,
        wait: Duration,
        act: impl FnOnce(&Self, u64) + Send + 'static,
    ) -> Timer {
        state.timers += 1;
        let number = state.timers;
        let this = self.this.clone();
        let task = self.runtime.spawn(async move {
            sleep(wait).await;
            if let Some(this) = this.upgrade() {
                act(&this, number);
            }
        });
        Timer {
            number,
            task: task.abort_handle(),
        }
    }

    /// `send(message)`
    fn send(&self, state: &mut State, message: ToHost) {
        self.ensure_child(state);
        let child = state.child.as_ref().filter(|_| !state.is_leaving);
        match child {
            // A host that takes no messages any more is about to be heard to have ended.
            Some(child) => drop(child.process.post(message)),
            None => state.queued.push(message),
        }
    }

    /// `ensureChild()`: starts a host when there is none and there may be one.
    fn ensure_child(&self, state: &mut State) {
        let may_start = state.child.is_none()
            && !state.is_held
            && !state.is_shutting_down
            && state.fallback.is_none()
            && state.restart.is_none()
            && self.policy.may_spawn();
        if !may_start {
            return;
        }
        state.runs += 1;
        let run = state.runs;
        let stderr = Arc::new(StderrTail::new(
            &self.parts.home_directory,
            self.parts.platform,
        ));
        let this = self.this.clone();
        let hear: HearHost = Box::new(move |news| {
            if let Some(this) = this.upgrade() {
                this.on_news(run, news);
            }
        });
        let process = match self.parts.launcher.start(&stderr, hear) {
            Ok(process) => process,
            Err(error) => {
                tracing::warn!("[pty-host] fork failed: {error}");
                let detail = UtilityCrashDetail::new(UtilityCrashCause::ForkFailed);
                self.policy.record_crash(None, None, Some(detail));
                self.after_host_lost(state, Duration::ZERO);
                return;
            }
        };
        state.host_app_nap = None;
        let queued = std::mem::take(&mut state.queued).into_iter();
        let still_wanted = queued.filter(|message| match message {
            ToHost::Request { id, .. } => state.pending.contains_key(id),
            _ => true,
        });
        for message in std::iter::once(ToHost::Init(self.parts.init.clone())).chain(still_wanted) {
            // See `send`.
            drop(process.post(message));
        }
        state.child = Some(Child {
            run,
            process,
            stderr,
        });
    }

    fn send_request(
        &self,
        state: &mut State,
        request: HostRequest,
        options: RequestOptions,
        take: TakeAnswer,
    ) {
        state.requests += 1;
        let id = state.requests;
        let method = request.method();
        let budget = options.timeout.unwrap_or(REQUEST_TIMEOUT);
        let execs_at_send = if method == HostMethod::Exec {
            state.execs_waiting()
        } else {
            0
        };
        let timer = self.request_timer(state, id, budget, options.guards_late_timer);
        let pending = Pending {
            method,
            budget,
            take,
            on_late: options.on_late,
            timer,
            due: Instant::now() + budget,
            is_guarded: options.guards_late_timer,
            was_rearmed: false,
            late_before_rearm_ms: 0,
            stderr: None,
            held_lines_before: 0,
            execs_at_send,
        };
        state.pending.insert(id, pending);
        self.send(state, ToHost::Request { id, request });
        let stderr = state.stderr().cloned();
        if let Some(pending) = state.pending.get_mut(&id) {
            pending.held_lines_before = stderr
                .as_ref()
                .map_or(0, |stderr| stderr.watchdog_lines_seen());
            pending.stderr = stderr;
        }
    }

    /// `armTimer(requestId, entry)`
    fn request_timer(
        &self,
        state: &mut State,
        id: u64,
        budget: Duration,
        is_guarded: bool,
    ) -> Timer {
        state.timers += 1;
        let number = state.timers;
        let armed_at_ms = self.parts.clock.now_ms();
        let this = self.this.clone();
        let task = self.runtime.spawn(async move {
            sleep(budget).await;
            let Some(this) = this.upgrade() else { return };
            let late_ms = (this.parts.clock.now_ms() - armed_at_ms - millis(budget)).max(0);
            if is_guarded {
                // An answer that is already here is read first.
                tokio::task::yield_now().await;
            }
            this.on_request_timer(id, number, late_ms);
        });
        Timer {
            number,
            task: task.abort_handle(),
        }
    }

    /// `onRequestTimer(requestId, timer, lateMs)`
    fn on_request_timer(&self, id: u64, number: u64, late_ms: i64) {
        self.change(|state| {
            let is_current = |pending: &Pending| pending.timer.number == number;
            let Some(pending) = state.pending.get(&id).filter(|pending| is_current(pending)) else {
                return;
            };
            let (method, budget, is_guarded) = (pending.method, pending.budget, pending.is_guarded);
            if is_guarded && late_ms as f64 > MAIN_TIMER_LATE_MS && !pending.was_rearmed {
                tracing::info!(
                    "[pty-host] the {method} request's timer fired {} s late; main's loop did not run, waiting again",
                    seconds(late_ms)
                );
                let timer = self.request_timer(state, id, budget, is_guarded);
                if let Some(pending) = state.pending.get_mut(&id) {
                    pending.was_rearmed = true;
                    pending.late_before_rearm_ms = late_ms;
                    pending.timer = timer;
                    pending.due = Instant::now() + budget;
                }
                return;
            }
            if let Some(pending) = state.pending.remove(&id) {
                self.time_out(state, id, pending, late_ms);
            }
        });
    }

    fn time_out(&self, state: &mut State, id: u64, pending: Pending, late_ms: i64) {
        let Pending { method, take, .. } = pending;
        let was_never_sent = state
            .queued
            .iter()
            .any(|message| matches!(message, ToHost::Request { id: queued, .. } if *queued == id));
        if was_never_sent {
            let message = format!("The pty host exited and did not answer {method} in time");
            self.deliveries
                .add(move || take(Err(HostRequestError::Exited(message))));
            return;
        }
        if let Some(on_late) = pending.on_late {
            state.late.insert(id, (pending.due, on_late));
            if state.late.len() > MAX_LATE_RESULTS {
                let waiting = state.late.iter().map(|(id, (due, _))| (*due, *id));
                if let Some((_, oldest)) = waiting.min() {
                    state.late.remove(&oldest);
                }
            }
        }
        let (stderr, held_lines_before) = (pending.stderr, pending.held_lines_before);
        let facts = TimeoutFacts {
            method: method.as_str().to_owned(),
            timer_late_ms: late_ms.max(pending.late_before_rearm_ms),
            host_held: Arc::new(move || {
                let stderr = stderr.as_ref()?;
                Some(stderr.watchdog_lines_seen() > held_lines_before)
            }),
            late_answer: None,
            exec_queue: (method == HostMethod::Exec).then(|| ExecQueue {
                at_send: pending.execs_at_send,
                at_timeout: state.execs_waiting(),
            }),
        };
        self.deliveries.add(move || {
            take(Err(HostRequestError::Timeout {
                method: facts.method.clone(),
                facts: Some(Arc::new(facts)),
            }));
        });
    }

    fn on_news(&self, run: u64, news: HostNews) {
        self.change(|state| {
            // A host that was replaced has no more to say.
            if state.child.as_ref().is_none_or(|child| child.run != run) {
                return;
            }
            match news {
                HostNews::Message(message) => self.on_message(state, message),
                HostNews::Exited(exit_code) => self.on_exit(state, exit_code),
            }
        });
    }

    /// `onHostMessage(child, message)`
    fn on_message(&self, state: &mut State, message: FromHost) {
        match message {
            FromHost::Reply { id, answer } => self.on_reply(state, id, answer),
            FromHost::Ready => {
                let is_restart = state.had_host || state.lost_since_ready;
                state.had_host = true;
                state.lost_since_ready = false;
                self.start_heartbeat(state);
                self.tell_host_up(state, is_restart);
            }
            FromHost::Log { level, text } => self.log_from_host(level, &text),
            FromHost::SlowSpan { label, ms } => {
                let monitor = Arc::clone(&self.parts.monitor);
                self.deliveries.add(move || {
                    monitor.record_relayed_sync_span(&format!("pty-host:{label}"), ms)
                });
            }
            FromHost::LagRecord(record) => {
                let monitor = Arc::clone(&self.parts.monitor);
                self.deliveries
                    .add(move || monitor.relay_record("pty-host", &record));
            }
            // `restartBudgets(method)`
            FromHost::BatchStarted(queued) => {
                let same = state
                    .pending
                    .iter()
                    .filter(|(_, pending)| pending.method.as_str() == queued.as_str());
                let same: Vec<_> = same
                    .map(|(id, pending)| (*id, pending.budget, pending.is_guarded))
                    .collect();
                for (id, budget, is_guarded) in same {
                    let timer = self.request_timer(state, id, budget, is_guarded);
                    if let Some(pending) = state.pending.get_mut(&id) {
                        pending.timer = timer;
                        pending.due = Instant::now() + budget;
                    }
                }
            }
            FromHost::Event(HostEvent::AppNapState { state: app_nap }) => {
                state.host_app_nap = Some(app_nap)
            }
            FromHost::Event(event) => {
                if let Some(listener) = state.listener.clone() {
                    self.deliveries.add(move || listener(event));
                }
            }
        }
    }

    fn on_reply(&self, state: &mut State, id: u64, answer: Answer) {
        if let Some(pending) = state.pending.remove(&id) {
            let take = pending.take;
            self.deliveries
                .add(move || take(answer.map_err(HostRequestError::Refused)));
        } else if let Some((_, on_late)) = state.late.remove(&id) {
            self.deliveries
                .add(move || on_late(answer.map_or(LateEnd::Failed, LateEnd::Answered)));
        }
    }

    fn tell_host_up(&self, state: &State, is_restart: bool) {
        if let Some(lifecycle) = state.lifecycle.clone() {
            self.deliveries.add(move || lifecycle.host_up(is_restart));
        }
    }

    /// `logFromHost(level, text)`. In a development build the host writes its errors to the same console itself.
    fn log_from_host(&self, level: LogLevel, text: &str) {
        match level {
            LogLevel::Log | LogLevel::Info => tracing::info!("[pty-host-log] {text}"),
            LogLevel::Warn => tracing::warn!("[pty-host-log] {text}"),
            LogLevel::Error if self.parts.is_packaged => tracing::error!("[pty-host-log] {text}"),
            LogLevel::Error => {}
        }
    }

    /// `onHostExit(child, exitCode, stderrTail)`
    fn on_exit(&self, state: &mut State, exit_code: Option<i64>) {
        let stderr = state
            .child
            .take()
            .map(|child| child.stderr as Arc<dyn StderrSource>);
        state.heartbeat = None;
        // A rejected promise tells whoever waits only after the code that rejected it, so after `host_down`.
        let unanswered = std::mem::take(&mut state.pending);
        let fail_unanswered = || {
            for pending in unanswered.into_values() {
                let take = pending.take;
                self.deliveries
                    .add(move || take(Err(HostRequestError::exited())));
            }
        };
        for (_, on_late) in std::mem::take(&mut state.late).into_values() {
            self.deliveries.add(move || on_late(LateEnd::Lost));
        }
        if state.is_shutting_down {
            fail_unanswered();
            return;
        }
        state.lost_since_ready = true;
        state.losses += 1;
        let losses = state.losses;
        let code = exit_code.map_or_else(|| "unknown".to_owned(), |code| code.to_string());
        tracing::error!(
            "[pty-host] exited unexpectedly (code {code}); every terminal it held has ended"
        );
        self.policy.record_crash(exit_code, stderr, None);
        if let Some(lifecycle) = state.lifecycle.clone() {
            self.deliveries.add(move || lifecycle.host_down(losses));
        }
        fail_unanswered();
        self.after_host_lost(state, Duration::ZERO);
    }

    /// `afterHostLost(firstAttemptDelayMs)`
    fn after_host_lost(&self, state: &mut State, wait: Duration) {
        if !state.is_shutting_down && state.restart.is_none() {
            state.restart = Some(self.after(state, wait, Self::on_restart_timer));
        }
    }

    fn on_restart_timer(&self, number: u64) {
        self.change(|state| {
            let is_due = state
                .restart
                .take_if(|timer| timer.number == number)
                .is_some();
            if !is_due || state.is_shutting_down {
                return;
            }
            if self.policy.exhausted() {
                self.switch_to_fallback(state);
                return;
            }
            self.ensure_child(state);
            if state.child.is_none() {
                self.after_host_lost(state, RESTART_POLL);
            }
        });
    }

    /// `switchToFallback()`
    fn switch_to_fallback(&self, state: &mut State) {
        let Some(start) = &self.parts.start_fallback else {
            tracing::error!(
                "[pty-host] gave up restarting and has no in-process fallback; terminals are unavailable"
            );
            return;
        };
        tracing::error!(
            "[pty-host] gave up restarting after repeated crashes; running terminals in the main process for the rest of this run"
        );
        self.parts.descriptors.mark_pty_host_running_in_main();
        let fallback = match start() {
            Ok(fallback) => fallback,
            Err(error) => {
                tracing::error!("[pty-host] the in-process fallback did not start: {error}");
                return;
            }
        };
        if let Some(listener) = state.listener.clone() {
            fallback.set_event_listener(listener);
        }
        for message in std::mem::take(&mut state.queued) {
            match message {
                ToHost::Init(_) => {}
                ToHost::Command(command) => fallback.post(command),
                ToHost::Request { id, request } => {
                    if let Some(pending) = state.pending.remove(&id) {
                        fallback.request(request, RequestOptions::default(), pending.take);
                    }
                }
            }
        }
        state.fallback = Some(fallback);
        self.tell_host_up(state, true);
    }
}

/// How long the host may take to answer that it keeps the agents.
const LEAVES_WITHIN: Duration = Duration::from_secs(2);

impl UtilityHostTransport {
    /// Leaves the host to the next app. After that this app has none, and starts none. When it fails, all is as before.
    ///
    /// # Errors
    /// When there is no host, or it does not keep the agents.
    pub async fn leave(&self, left: LeaveHost) -> Result<(), LinkError> {
        let leaving = self.change(|state| {
            let process = Arc::clone(&state.child.as_ref()?.process);
            state.is_leaving = true;
            Some(process.leave(left))
        });
        let Some(leaving) = leaving else {
            return Err(LinkError::ConnectionLost);
        };
        let answer = tokio::time::timeout(LEAVES_WITHIN, leaving).await;
        let answer = answer.unwrap_or(Err(LinkError::ConnectionLost));
        self.change(|state| {
            state.is_leaving = false;
            if answer.is_ok() {
                state.is_shutting_down = true;
                state.heartbeat = None;
                state.restart = None;
                // Hangs up. What was said meanwhile was about terminals that the next app has.
                state.child = None;
                state.queued.clear();
                return;
            }
            for message in std::mem::take(&mut state.queued) {
                self.send(state, message);
            }
        });
        answer
    }
}

impl HostTransport for UtilityHostTransport {
    fn post(&self, command: HostCommand) {
        self.post_start(command);
    }

    fn post_start(&self, command: HostCommand) -> u64 {
        let (losses, passed_on) = self.change(|state| {
            if let Some(fallback) = &state.fallback {
                return (state.losses, Some((Arc::clone(fallback), command)));
            }
            self.send(state, ToHost::Command(command));
            (state.losses, None)
        });
        if let Some((fallback, command)) = passed_on {
            fallback.post(command);
        }
        losses
    }

    fn request(&self, request: HostRequest, options: RequestOptions, take: TakeAnswer) {
        let passed_on = self.change(|state| {
            if let Some(fallback) = &state.fallback {
                return Some((Arc::clone(fallback), request, options, take));
            }
            self.send_request(state, request, options, take);
            None
        });
        if let Some((fallback, request, options, take)) = passed_on {
            fallback.request(request, options, take);
        }
    }

    fn set_event_listener(&self, listener: HearEvent) {
        self.change(|state| {
            if let Some(fallback) = &state.fallback {
                fallback.set_event_listener(Arc::clone(&listener));
            }
            state.listener = Some(listener);
        });
    }

    fn set_lifecycle_listener(&self, listener: Arc<dyn HostLifecycle>) {
        self.change(|state| state.lifecycle = Some(listener));
    }

    fn host_pid(&self) -> Option<u32> {
        lock(&self.state).child.as_ref()?.process.pid()
    }

    fn stop_lost_pty_tree(&self, pid: u32) {
        self.parts.trees.kill_child_tree_by_pid(pid);
    }

    /// `shutdown(exitWaitMs)`
    fn shut_down(&self, exit_wait: Option<Duration>) {
        let is_first = self.change(|state| {
            state.heartbeat = None;
            state.restart = None;
            !std::mem::replace(&mut state.is_shutting_down, true)
        });
        if !is_first {
            return;
        }
        self.record_stall_at_quit();
        let fallback = self.change(|state| {
            if let Some(child) = &state.child {
                let shutdown = HostCommand::Shutdown {
                    exit_wait_ms: exit_wait.map(|wait| wait.as_millis() as u64),
                };
                if child.process.post(ToHost::Command(shutdown)).is_err() {
                    child.process.kill();
                }
            }
            state.fallback.clone()
        });
        if let Some(fallback) = fallback {
            fallback.shut_down(None);
        }
    }
}
