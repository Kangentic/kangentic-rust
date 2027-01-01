//! When the service works: its jobs one after another, and its timers.

use std::collections::{BTreeMap, HashMap};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Weak};
use std::time::Duration;

use futures_util::FutureExt;
use kangentic_config::outside::Later;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;

use super::{Inner, State};
use crate::store::connection::lock;
use crate::worker::calls::CallError;

/// The jobs, each of which starts when the one before it has ended.
pub(super) struct JobChain(mpsc::UnboundedSender<Later<()>>);

impl JobChain {
    pub(super) fn start(runtime: &Handle) -> Self {
        let (jobs, mut queued) = mpsc::unbounded_channel::<Later<()>>();
        runtime.spawn(async move {
            while let Some(job) = queued.recv().await {
                // The panic hook has said why it panicked. The jobs after it go on.
                let _ = AssertUnwindSafe(job).catch_unwind().await;
            }
        });
        Self(jobs)
    }

    fn push(&self, job: Later<()>) {
        // It is refused only while the runtime ends.
        let _ = self.0.send(job);
    }
}

/// What a timer is for. There is one of a kind for each session, conversation or project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Timer {
    Finalize,
    LiveIndex,
    CommandTerminal,
    Archive,
    TaskRecords,
    /// Branches may be read whole now.
    DeferredBranch,
    SummaryPush,
    AskEveryProject,
}

type TimerKey = (Timer, String);
type TimerWork = Box<dyn FnOnce(&Arc<Inner>) + Send>;

/// The timers that run. Each has a number, which tells it from an earlier one for the same thing.
#[derive(Default)]
pub(super) struct Timers {
    last: u64,
    armed: HashMap<TimerKey, (u64, TimerWork)>,
}

impl Timers {
    pub(super) fn clear(&mut self) {
        self.armed.clear();
    }

    /// The work of this timer. None when it was stopped or started over.
    fn take(&mut self, key: &TimerKey, number: u64) -> Option<TimerWork> {
        if self.armed.get(key)?.0 != number {
            return None;
        }
        self.armed.remove(key).map(|(_, work)| work)
    }
}

/// When a timer is due, and its number.
type Due = (Instant, u64);

/// Tells the task that waits for the timers of a new one. The task ends with it.
pub(super) struct TimerQueue(mpsc::UnboundedSender<(Due, TimerKey)>);

impl TimerQueue {
    /// One task waits for all of them, so that two with the same delay are done in the order they were
    /// started. A conversation is indexed before it is archived.
    pub(super) fn start(service: Weak<Inner>, runtime: &Handle) -> Self {
        let (queue, armed) = mpsc::unbounded_channel();
        runtime.spawn(run_timers(service, armed));
        Self(queue)
    }
}

async fn run_timers(service: Weak<Inner>, mut armed: mpsc::UnboundedReceiver<(Due, TimerKey)>) {
    let mut waiting: BTreeMap<Due, TimerKey> = BTreeMap::new();
    loop {
        let next = waiting.first_key_value().map(|((at, _), _)| *at);
        tokio::select! {
            biased;
            started = armed.recv() => {
                let Some((due, key)) = started else {
                    return;
                };
                waiting.insert(due, key);
            }
            () = async {
                match next {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending().await,
                }
            } => {
                let Some(((_, number), key)) = waiting.pop_first() else {
                    continue;
                };
                let Some(service) = service.upgrade() else {
                    return;
                };
                let work = lock(&service.state).timers.take(&key, number);
                if let Some(work) = work {
                    // As with a job, a panic does not end the timers after it.
                    let _ = catch_unwind(AssertUnwindSafe(|| work(&service)));
                }
            }
        }
    }
}

impl Inner {
    /// Queues a job. Nobody waits for it, so a failure ends here.
    ///
    /// What the worker answers is reported where the answer arrives (`retrieval_client`), and nothing else can
    /// fail in a job. The original also reports a mistake in the code of the job itself (`stage: 'job'`).
    pub(super) fn chain(&self, job: impl Future<Output = Result<(), CallError>> + Send + 'static) {
        self.jobs.push(Box::pin(async move {
            if let Err(error) = job.await {
                tracing::warn!("[retrieval] job failed: {error}");
            }
        }));
    }

    /// Queues a job and waits for it. Its failure is its caller's, and the next job starts all the same.
    pub(super) async fn on_chain<T: Send + 'static>(
        &self,
        job: impl Future<Output = Result<T, CallError>> + Send + 'static,
    ) -> Result<T, CallError> {
        let (done, answer) = oneshot::channel();
        self.jobs.push(Box::pin(async move {
            // Its caller may have gone.
            let _ = done.send(job.await);
        }));
        answer
            .await
            .unwrap_or_else(|_| Err(CallError::Unavailable("the app is closing".to_owned())))
    }

    /// Does `work` after `delay`. A timer of the same kind for the same thing starts over.
    pub(super) fn arm(
        &self,
        timer: Timer,
        id: &str,
        delay: Duration,
        work: impl FnOnce(&Arc<Self>) + Send + 'static,
    ) {
        let mut state = lock(&self.state);
        self.arm_in(&mut state, (timer, id.to_owned()), delay, Box::new(work));
    }

    /// The same, except that a timer that runs already goes on.
    pub(super) fn arm_once(
        &self,
        timer: Timer,
        id: &str,
        delay: Duration,
        work: impl FnOnce(&Arc<Self>) + Send + 'static,
    ) {
        let mut state = lock(&self.state);
        let key = (timer, id.to_owned());
        if !state.timers.armed.contains_key(&key) {
            self.arm_in(&mut state, key, delay, Box::new(work));
        }
    }

    fn arm_in(&self, state: &mut State, key: TimerKey, delay: Duration, work: TimerWork) {
        if state.disposed {
            return;
        }
        state.timers.last += 1;
        let number = state.timers.last;
        state.timers.armed.insert(key.clone(), (number, work));
        // It is refused only while the runtime ends.
        let _ = self
            .timer_queue
            .0
            .send(((Instant::now() + delay, number), key));
    }

    /// How long it is until whole branches may be read.
    pub(super) fn until_branch_full_reads(&self) -> Duration {
        let wait = self.branch_full_reads_from - self.parts.clock.now_ms();
        Duration::from_millis(u64::try_from(wait).unwrap_or(0))
    }

    pub(super) fn may_read_whole_branches(&self) -> bool {
        self.until_branch_full_reads().is_zero()
    }
}
