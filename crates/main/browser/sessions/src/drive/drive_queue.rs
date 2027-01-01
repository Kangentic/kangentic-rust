//! One call at a time on a page.
//!
//! A click and typed text are several commands each. Two calls that overlap would mix them, and neither
//! could tell. Pages do not wait for each other.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_shared_domain::js;
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use tokio::time::Instant;

use crate::registry::guest_stores::GuestId;
use crate::sync::lock;

/// How long a call has, its wait in the queue and its own work together. Above the slowest bounded call,
/// which is a navigation.
pub const GUEST_DRIVE_WAIT_TIMEOUT: Duration = Duration::from_secs(30);

/// A call that ran out of time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{}", self.text())]
pub struct GuestBusyError {
    pub waited_ms: u64,
    /// It ran out in its own work, not in the queue. That work goes on.
    pub body_started: bool,
}

impl GuestBusyError {
    fn text(&self) -> String {
        #[expect(clippy::cast_precision_loss, reason = "a wait is far below 2^52 ms")]
        let seconds = js::round(self.waited_ms as f64 / 1000.0);
        if self.body_started {
            format!(
                "This call started but had not finished {seconds}s after it was sent. The page may be busy in its \
                 own code. The call was not cancelled and may still complete, so check the page before sending it \
                 again."
            )
        } else {
            format!(
                "This call waited {seconds}s for its turn on the Browser pane. Another agent may be driving it, or \
                 an earlier call of yours may still be waiting on the page. Retry. A task has exactly one browser \
                 surface, so there is no second one to take: if another agent keeps holding it, the agents working \
                 on this task need to coordinate rather than each assume exclusive control."
            )
        }
    }
}

struct Queue {
    /// Ends when the last call that joined is done.
    last: oneshot::Receiver<()>,
    /// Calls waiting and running.
    depth: usize,
}

/// Where a call is. It leaves `QUEUED` once, so its caller and its work never disagree on whether it began.
const QUEUED: u8 = 0;
const STARTED: u8 = 1;
const GIVEN_UP: u8 = 2;

fn leave_queue(stage: &AtomicU8, to: u8) -> bool {
    stage
        .compare_exchange(QUEUED, to, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok()
}

type Queues = Arc<Mutex<HashMap<GuestId, Queue>>>;

pub struct GuestDriveQueues {
    queues: Queues,
    runtime: Handle,
}

/// A call's place in the queue. It leaves when this drops, a panic included.
struct Place<Idle: FnOnce()> {
    queues: Queues,
    guest: GuestId,
    /// Runs when the page has no call left after this one.
    on_idle: Option<Idle>,
    /// Dropped after `drop` has counted the depth down.
    _done: oneshot::Sender<()>,
}

impl<Idle: FnOnce()> Place<Idle> {
    /// Whether the page has no call left.
    fn leave(&self) -> bool {
        let mut queues = lock(&self.queues);
        let is_last = queues.get_mut(&self.guest).is_none_or(|queue| {
            queue.depth -= 1;
            queue.depth == 0
        });
        if is_last {
            queues.remove(&self.guest);
        }
        is_last
    }
}

impl<Idle: FnOnce()> Drop for Place<Idle> {
    fn drop(&mut self) {
        if self.leave()
            && let Some(on_idle) = self.on_idle.take()
        {
            on_idle();
        }
    }
}

impl GuestDriveQueues {
    #[must_use]
    pub fn new(runtime: Handle) -> Self {
        Self {
            queues: Arc::default(),
            runtime,
        }
    }

    fn join<Idle: FnOnce()>(
        &self,
        guest: GuestId,
        on_idle: Idle,
    ) -> (Place<Idle>, Option<oneshot::Receiver<()>>) {
        let (done, last) = oneshot::channel();
        let place = Place {
            queues: Arc::clone(&self.queues),
            guest,
            on_idle: Some(on_idle),
            _done: done,
        };
        let mut queues = lock(&self.queues);
        let Some(queue) = queues.get_mut(&guest) else {
            queues.insert(guest, Queue { last, depth: 1 });
            return (place, None);
        };
        queue.depth += 1;
        (place, Some(std::mem::replace(&mut queue.last, last)))
    }

    /// Runs `body` when every call before it on this page is done. A call that runs out of time in the queue
    /// is dropped when its turn comes, also when its caller went away. One that has started always runs to its end, whatever its caller was
    /// told and even when its caller went away: half a click would leave the page torn.
    ///
    /// `on_idle` runs after it when no other call is left for the page. It follows the work, not the answer.
    ///
    /// # Errors
    /// When the call is not done within `timeout`.
    pub async fn run<Body>(
        &self,
        guest: GuestId,
        timeout: Duration,
        body: Body,
        on_idle: impl FnOnce() + Send + 'static,
    ) -> Result<Body::Output, GuestBusyError>
    where
        Body: Future + Send + 'static,
        Body::Output: Send + 'static,
    {
        let started_waiting = Instant::now();
        let stage = Arc::new(AtomicU8::new(QUEUED));
        let (place, before) = self.join(guest, on_idle);
        let mut call = self.runtime.spawn({
            let stage = Arc::clone(&stage);
            async move {
                let _place = place;
                if let Some(before) = before {
                    // It ends with an error, because nothing is ever sent.
                    let _ = before.await;
                    if started_waiting.elapsed() >= timeout {
                        return None;
                    }
                }
                if !leave_queue(&stage, STARTED) {
                    return None;
                }
                Some(body.await)
            }
        });
        let busy = || GuestBusyError {
            waited_ms: u64::try_from(started_waiting.elapsed().as_millis()).unwrap_or(u64::MAX),
            body_started: stage.load(Ordering::SeqCst) == STARTED,
        };
        match tokio::time::timeout(timeout, &mut call).await {
            Ok(Ok(Some(output))) => Ok(output),
            Ok(Err(failure)) if failure.is_panic() => {
                std::panic::resume_unwind(failure.into_panic())
            }
            // The runtime is ending.
            Ok(_) => Err(busy()),
            Err(_) => {
                leave_queue(&stage, GIVEN_UP);
                Err(busy())
            }
        }
    }

    /// Runs `work` when the page has no call waiting or running, and lets none join before it is done. So it must
    /// not wait. `None` when there is one.
    pub fn while_idle<Output>(
        &self,
        guest: GuestId,
        work: impl FnOnce() -> Output,
    ) -> Option<Output> {
        let queues = lock(&self.queues);
        (!queues.contains_key(&guest)).then(work)
    }

    /// Calls waiting and running on this page.
    #[must_use]
    pub fn depth(&self, guest: GuestId) -> usize {
        lock(&self.queues)
            .get(&guest)
            .map_or(0, |queue| queue.depth)
    }
}
