//! When the service works: its jobs one after another, and its timers.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use kangentic_app_config::outside::Later;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot};
use tokio::task::AbortHandle;

use super::Inner;
use crate::calls::CallError;
use crate::connection::lock;

/// The jobs, each of which starts when the one before it has ended.
pub(super) struct JobChain(mpsc::UnboundedSender<Later<()>>);

impl JobChain {
    pub(super) fn start(runtime: &Handle) -> Self {
        let (jobs, mut queued) = mpsc::unbounded_channel::<Later<()>>();
        runtime.spawn(async move {
            while let Some(job) = queued.recv().await {
                job.await;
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

#[derive(Default)]
pub(super) struct Timers {
    last: u64,
    armed: HashMap<(Timer, String), (u64, AbortHandle)>,
}

impl Timers {
    pub(super) fn clear(&mut self) {
        for (_, (_, timer)) in self.armed.drain() {
            timer.abort();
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
        self: &Arc<Self>,
        timer: Timer,
        id: &str,
        delay: Duration,
        work: impl FnOnce(&Arc<Self>) + Send + 'static,
    ) {
        let mut state = lock(&self.state);
        if state.disposed {
            return;
        }
        state.timers.last += 1;
        let number = state.timers.last;
        let key = (timer, id.to_owned());
        let service = Arc::downgrade(self);
        let due = key.clone();
        let armed = self.runtime.spawn(async move {
            tokio::time::sleep(delay).await;
            let Some(service) = service.upgrade() else {
                return;
            };
            {
                let mut state = lock(&service.state);
                // Another may have taken its place just now.
                if state
                    .timers
                    .armed
                    .get(&due)
                    .is_none_or(|(armed, _)| *armed != number)
                {
                    return;
                }
                state.timers.armed.remove(&due);
            }
            work(&service);
        });
        if let Some((_, replaced)) = state.timers.armed.insert(key, (number, armed.abort_handle())) {
            replaced.abort();
        }
    }

    /// The same, except that a timer that runs already goes on.
    pub(super) fn arm_once(
        self: &Arc<Self>,
        timer: Timer,
        id: &str,
        delay: Duration,
        work: impl FnOnce(&Arc<Self>) + Send + 'static,
    ) {
        if !lock(&self.state)
            .timers
            .armed
            .contains_key(&(timer, id.to_owned()))
        {
            self.arm(timer, id, delay, work);
        }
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
