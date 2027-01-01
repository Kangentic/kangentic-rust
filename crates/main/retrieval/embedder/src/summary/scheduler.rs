//! When summaries are written (`summary-scheduler.ts`): one pass at a time for the whole app, and the next one soon
//! after while tasks are left. A project that is caught up costs one query for each change of its board.
//!
//! A pass that fails waits before it is tried again. When the agent itself fails, every project waits, because
//! it is the same agent for all of them.
//!
//! The original runs on one thread. Here each of its steps between two waits is done under one lock, and what a
//! step wants from outside is done after it, in its order: see [`Step`].

use std::sync::{Arc, Mutex};
use std::time::Duration;

use indexmap::{IndexMap, IndexSet};
use kangentic_agent_common::clock::Clock;
use kangentic_retrieval_index::app::Caught;
use kangentic_retrieval_index::retrieval_service::{
    CreateSummaryScheduler, SummaryScheduler, SummarySchedulerStatus, SummaryWork,
};
use kangentic_retrieval_index::worker::calls::CallError;
use kangentic_shared_types::{KnowledgeGraphSummaryCountsState, Number};
use tokio::runtime::Handle;

use super::pass::{RunSummaryPass, SummaryPass, SummaryPassResult};
use crate::lock;

/// The batches of a pass, all asked for at once.
const PASS_BATCHES: usize = 3;
/// Lets others go first. It is not there to go slowly.
const PASS_GAP: Duration = Duration::from_secs(1);
const FAILURE_BACKOFF: Duration = Duration::from_secs(5 * 60);

/// Ends a timer that has not fired.
pub type CancelTimer = Box<dyn FnOnce() + Send>;

/// Runs something later.
pub trait Timers: Send + Sync {
    fn after(&self, delay: Duration, fire: Box<dyn FnOnce() + Send>) -> CancelTimer;
}

/// Those of this runtime. Any thread may set one.
#[derive(Debug, Clone)]
pub struct RuntimeTimers(pub Handle);

impl Timers for RuntimeTimers {
    fn after(&self, delay: Duration, fire: Box<dyn FnOnce() + Send>) -> CancelTimer {
        let waiting = self.0.spawn(async move {
            tokio::time::sleep(delay).await;
            fire();
        });
        Box::new(move || waiting.abort())
    }
}

/// What the scheduler works with.
pub struct SummarySchedulerParts {
    pub run_pass: RunSummaryPass,
    pub timers: Arc<dyn Timers>,
    pub clock: Arc<dyn Clock>,
    /// Where the passes run. The search service may ask for one on a thread outside of it.
    pub runtime: Handle,
}

/// The scheduler, as the search service takes it.
pub fn create_summary_scheduler(parts: SummarySchedulerParts) -> CreateSummaryScheduler {
    Box::new(|work| {
        let state = Mutex::default();
        Arc::new(Scheduler(Arc::new(Inner { parts, work, state })))
    })
}

struct Scheduler(Arc<Inner>);

struct Inner {
    parts: SummarySchedulerParts,
    work: Arc<dyn SummaryWork>,
    state: Mutex<State>,
}

/// A project's timer for its next pass.
struct Waiting {
    /// A timer that was replaced can fire on another thread before it is ended. Its number is then an old one.
    number: u64,
    cancel: CancelTimer,
}

/// The wait after a pass whose call failed.
struct CallBackoff {
    project_id: String,
    retry_at: i64,
}

/// The passes since the app last had nothing to write.
struct RateRun {
    started_at: i64,
    written: usize,
}

/// The maps keep their order, because the original goes through its own in it.
#[derive(Default)]
struct State {
    is_disposed: bool,
    running: Option<String>,
    /// The projects that wait for their turn.
    pending: IndexSet<String>,
    timers: IndexMap<String, Waiting>,
    timer_number: u64,
    /// When a project that failed alone is tried again.
    retry_at: IndexMap<String, i64>,
    call_backoff: Option<CallBackoff>,
    /// The tasks the agent passed over in this run of the app.
    skip: IndexMap<String, IndexSet<String>>,
    /// The fingerprint a project had when nothing was left to write.
    caught_up_at: IndexMap<String, String>,
    rate_run: Option<RateRun>,
    /// What was last told about each project.
    reported: IndexMap<String, (SummarySchedulerStatus, usize)>,
}

const WRITING: SummarySchedulerStatus = SummarySchedulerStatus {
    state: KnowledgeGraphSummaryCountsState::Writing,
    retry_at_ms: None,
};
const IDLE: SummarySchedulerStatus = SummarySchedulerStatus {
    state: KnowledgeGraphSummaryCountsState::Idle,
    retry_at_ms: None,
};

const fn retrying(at: i64) -> SummarySchedulerStatus {
    SummarySchedulerStatus {
        state: KnowledgeGraphSummaryCountsState::Retrying,
        retry_at_ms: Some(at),
    }
}

impl State {
    /// Waits after a failure of its own. Only its timer starts its next pass.
    fn is_backing_off(&self, project_id: &str, now: i64) -> bool {
        self.retry_at.get(project_id).is_some_and(|at| *at > now)
    }

    /// Every project waits after a failed call.
    fn is_call_backing_off(&self, now: i64) -> bool {
        self.call_backoff
            .as_ref()
            .is_some_and(|backoff| backoff.retry_at > now)
    }

    /// Waits for its next pass, and not after a failure.
    fn has_gap_timer(&self, project_id: &str) -> bool {
        let failed_a_call = |backoff: &CallBackoff| backoff.project_id == project_id;
        self.timers.contains_key(project_id)
            && !self.retry_at.contains_key(project_id)
            && !self.call_backoff.as_ref().is_some_and(failed_a_call)
    }

    fn status(&self, project_id: &str) -> SummarySchedulerStatus {
        if self.running.as_deref() == Some(project_id) {
            return WRITING;
        }
        if let Some(at) = self.retry_at.get(project_id) {
            return retrying(*at);
        }
        let is_pending = self.pending.contains(project_id);
        if let Some(backoff) = &self.call_backoff
            && (backoff.project_id == project_id || is_pending)
        {
            return retrying(backoff.retry_at);
        }
        if is_pending || self.has_gap_timer(project_id) {
            WRITING
        } else {
            IDLE
        }
    }

    fn skipped(&self, project_id: &str) -> usize {
        self.skip.get(project_id).map_or(0, IndexSet::len)
    }

    /// The projects whose status or number of skipped tasks is another one than was last told.
    fn take_changes(&mut self) -> Vec<String> {
        if self.is_disposed {
            return Vec::new();
        }
        let known = self.reported.keys().chain(&self.pending);
        let known = known.chain(self.timers.keys()).chain(self.retry_at.keys());
        let known = known.chain(self.skip.keys()).chain(&self.running);
        let known = known.chain(self.call_backoff.iter().map(|backoff| &backoff.project_id));
        let known: IndexSet<String> = known.cloned().collect();
        let mut changed = Vec::new();
        for project_id in known {
            let now = (self.status(&project_id), self.skipped(&project_id));
            let is_news = match self.reported.get(&project_id) {
                Some(last) => *last != now,
                None => now.0 != IDLE || self.skip.contains_key(&project_id),
            };
            if is_news {
                self.reported.insert(project_id.clone(), now);
                changed.push(project_id);
            }
        }
        changed
    }
}

/// One step of the scheduler, with the lock held. It asks nobody else: a pass it starts and the changes it tells
/// of come after the lock is given back, so that the app may ask the scheduler back.
struct Step<'step> {
    inner: &'step Arc<Inner>,
    state: &'step mut State,
    now: i64,
    is_enabled: bool,
    /// The project whose pass is to start.
    starts: Option<String>,
}

impl Step<'_> {
    fn cancel_timer(&mut self, project_id: &str) {
        if let Some(waiting) = self.state.timers.shift_remove(project_id) {
            (waiting.cancel)();
        }
    }

    /// Sets the project's timer. An older one keeps its place among the others.
    fn set_timer(&mut self, project_id: &str, delay: Duration, fire: fn(&mut Step<'_>, &str)) {
        self.state.timer_number += 1;
        let number = self.state.timer_number;
        let (inner, id) = (Arc::clone(self.inner), project_id.to_owned());
        let cancel = self.inner.parts.timers.after(
            delay,
            Box::new(move || {
                inner.step(|step| {
                    let is_current = |waiting: &Waiting| waiting.number == number;
                    if step.state.timers.get(&id).is_some_and(is_current) {
                        step.state.timers.shift_remove(&id);
                        fire(step, &id);
                    }
                });
            }),
        );
        let waiting = Waiting { number, cancel };
        if let Some(replaced) = self.state.timers.insert(project_id.to_owned(), waiting) {
            (replaced.cancel)();
        }
    }

    fn start(&mut self, project_id: &str) {
        self.state.running = Some(project_id.to_owned());
        self.starts = Some(project_id.to_owned());
    }

    fn request(&mut self, project_id: &str) {
        if self.state.is_disposed
            || !self.is_enabled
            || self.state.is_backing_off(project_id, self.now)
        {
            return;
        }
        if self.state.running.is_some() || self.state.is_call_backing_off(self.now) {
            self.state.pending.insert(project_id.to_owned());
        } else {
            self.start(project_id);
        }
    }

    /// Starts the first project that waits and may run. When summaries are off, none waits any longer.
    fn run_next_pending(&mut self) {
        while !self.state.is_call_backing_off(self.now)
            && let Some(project_id) = self.state.pending.shift_remove_index(0)
        {
            if self.is_enabled && !self.state.is_backing_off(&project_id, self.now) {
                self.start(&project_id);
                return;
            }
        }
    }

    fn end_backoff(&mut self, project_id: &str) {
        if self.state.retry_at.shift_remove(project_id).is_some() {
            self.cancel_timer(project_id);
        }
        if let Some(ended) = self.state.call_backoff.take() {
            self.cancel_timer(&ended.project_id);
            self.state.pending.insert(ended.project_id);
            if self.state.running.is_none() {
                self.run_next_pending();
            }
        }
    }

    fn schedule_again(&mut self, project_id: &str, after_failure: bool) {
        let delay = if after_failure {
            self.state
                .retry_at
                .insert(project_id.to_owned(), self.later(FAILURE_BACKOFF));
            FAILURE_BACKOFF
        } else {
            self.state.retry_at.shift_remove(project_id);
            PASS_GAP
        };
        self.set_timer(project_id, delay, |step, project_id| {
            step.state.retry_at.shift_remove(project_id);
            step.request(project_id);
        });
    }

    /// Every project waits. Then the queue goes on with the one that failed at its end: a project whose own batch
    /// always fails would otherwise hold back the others for good.
    fn start_call_backoff(&mut self, project_id: &str) {
        self.state.retry_at.shift_remove(project_id);
        self.state.call_backoff = Some(CallBackoff {
            project_id: project_id.to_owned(),
            retry_at: self.later(FAILURE_BACKOFF),
        });
        self.set_timer(project_id, FAILURE_BACKOFF, |step, project_id| {
            step.state
                .call_backoff
                .take_if(|backoff| backoff.project_id == project_id);
            step.state.pending.shift_remove(project_id);
            step.state.pending.insert(project_id.to_owned());
            if step.state.running.is_none() {
                step.run_next_pending();
            }
        });
    }

    fn later(&self, delay: Duration) -> i64 {
        self.now
            .saturating_add(i64::try_from(delay.as_millis()).unwrap_or(i64::MAX))
    }

    /// After a run. `result` is None when it had nothing to do, or failed before its pass.
    fn finish(&mut self, project_id: &str, result: Option<&SummaryPassResult>) {
        self.state.running = None;
        if self.state.is_disposed {
            return;
        }
        // The wait first, so that a request from during the pass does not run the failed call again at once.
        match result {
            Some(result) if result.call_failed => self.start_call_backoff(project_id),
            Some(result) if result.failed || result.remaining > 0 => {
                self.schedule_again(project_id, result.failed);
            }
            _ => {}
        }
        self.run_next_pending();
        let state = &mut *self.state;
        let is_between_passes = state.timers.keys().any(|id| state.has_gap_timer(id));
        if state.running.is_none() && state.pending.is_empty() && !is_between_passes {
            state.rate_run = None;
        }
    }
}

/// Why a run ended before its pass.
#[derive(Debug, thiserror::Error)]
enum RunError {
    #[error("{}", .0.message)]
    Writer(Caught),
    #[error(transparent)]
    Before(#[from] CallError),
}

impl Inner {
    /// Does a step, and then what it asked for.
    fn step(self: &Arc<Self>, work: impl FnOnce(&mut Step<'_>)) {
        let is_enabled = self.work.is_enabled();
        let now = self.parts.clock.now_ms();
        let (starts, changed) = {
            let mut state = lock(&self.state);
            let mut step = Step {
                inner: self,
                state: &mut state,
                now,
                is_enabled,
                starts: None,
            };
            work(&mut step);
            let starts = step.starts;
            (starts, state.take_changes())
        };
        if let Some(project_id) = starts {
            self.start(project_id, now);
        }
        for project_id in changed {
            self.work.on_status_changed(&project_id);
        }
    }

    fn start(self: &Arc<Self>, project_id: String, now: i64) {
        let inner = Arc::clone(self);
        self.parts.runtime.spawn(async move {
            let result = inner.run(&project_id, now).await;
            let result = result.unwrap_or_else(|error| {
                lock(&inner.state).caught_up_at.shift_remove(&project_id);
                tracing::warn!("[retrieval] summary pass failed: {error}");
                None
            });
            inner.step(|step| step.finish(&project_id, result.as_ref()));
        });
    }

    fn may_go_on(&self) -> bool {
        !lock(&self.state).is_disposed && self.work.is_enabled()
    }

    /// The project's pass, unless nothing changed since it was caught up or no agent can write.
    async fn run(
        self: &Arc<Self>,
        project_id: &str,
        started_at: i64,
    ) -> Result<Option<SummaryPassResult>, RunError> {
        let work = &self.work;
        let fingerprint = async || work.read_fingerprint(project_id).await.ok().flatten();
        let before = fingerprint().await;
        if before.is_some() && lock(&self.state).caught_up_at.get(project_id) == before.as_ref() {
            return Ok(None);
        }
        let writer = work
            .resolve_writer(project_id)
            .await
            .map_err(RunError::Writer)?;
        let Some(writer) = writer.filter(|_| self.may_go_on()) else {
            return Ok(None);
        };
        work.before_pass(project_id).await?;
        // Read again: what changes while the pass runs is then news to the next request.
        let fingerprint = fingerprint().await;
        let skip = {
            let mut state = lock(&self.state);
            let skip = state.skip.entry(project_id.to_owned()).or_default();
            skip.iter().cloned().collect()
        };
        let inner = Arc::clone(self);
        let result = (self.parts.run_pass)(SummaryPass {
            project_id: project_id.to_owned(),
            writer,
            max_batches: PASS_BATCHES,
            should_continue: Arc::new(move || inner.may_go_on()),
            skip,
        })
        .await;
        let SummaryPassResult {
            written, remaining, ..
        } = result;
        tracing::info!(
            "[retrieval] summaries project={project_id} written={written} remaining={remaining} unanswered={}{}",
            result.unanswered.len(),
            if result.failed { " failed" } else { "" }
        );
        let is_caught_up = !result.failed && remaining == 0;
        // Not there when it was forgotten while the pass ran: the tasks are then asked for again.
        if let Some(skip) = lock(&self.state).skip.get_mut(project_id) {
            skip.extend(result.unanswered.iter().cloned());
        }
        // After that, because the listener reads how many were passed over.
        if written > 0 {
            work.on_written(project_id, is_caught_up);
        }
        let mut state = lock(&self.state);
        // The original says so also when `invalidate` came while the pass ran. Summaries that were marked then
        // wait for the next change of the board.
        match fingerprint.filter(|_| is_caught_up) {
            Some(fingerprint) => state
                .caught_up_at
                .insert(project_id.to_owned(), fingerprint),
            None => state.caught_up_at.shift_remove(project_id),
        };
        if result.call_failed {
            state.rate_run = None;
        } else if written > 0 {
            let first = RateRun {
                started_at,
                written: 0,
            };
            state.rate_run.get_or_insert(first).written += written;
        }
        drop(state);
        Ok(Some(result))
    }
}

impl SummaryScheduler for Scheduler {
    fn request(&self, project_id: &str) {
        self.0.step(|step| step.request(project_id));
    }

    fn skipped(&self, project_id: &str) -> usize {
        lock(&self.0.state).skipped(project_id)
    }

    fn status(&self, project_id: &str) -> SummarySchedulerStatus {
        lock(&self.0.state).status(project_id)
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "a count and a span of time fit a JavaScript number"
    )]
    fn written_per_minute(&self) -> Option<Number> {
        let now = self.0.parts.clock.now_ms();
        let state = lock(&self.0.state);
        let run = state.rate_run.as_ref().filter(|run| run.written > 0)?;
        let elapsed = now.saturating_sub(run.started_at).max(1);
        Some(Number::new(run.written as f64 / elapsed as f64 * 60_000.0))
    }

    fn invalidate(&self, project_id: &str) {
        self.0.step(|step| {
            step.state.caught_up_at.shift_remove(project_id);
            step.state.skip.shift_remove(project_id);
            step.end_backoff(project_id);
        });
    }

    fn end_backoff(&self, project_id: &str) {
        self.0.step(|step| step.end_backoff(project_id));
    }

    fn dispose(&self) {
        let mut state = lock(&self.0.state);
        state.is_disposed = true;
        for (_, waiting) in std::mem::take(&mut state.timers) {
            (waiting.cancel)();
        }
        state.retry_at.clear();
        state.call_backoff = None;
        state.pending.clear();
        state.rate_run = None;
    }
}
