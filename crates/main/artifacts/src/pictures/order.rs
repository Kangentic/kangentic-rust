//! One hidden page at a time, because ten at once made Chromium fail some of them.

use std::sync::Mutex;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, Shared};
use tokio::sync::oneshot;
use tokio::time::{Instant, timeout_at};

use crate::lock;

/// How long a capture that never ends holds up the next one.
pub const CAPTURE_QUEUE_RELEASE: Duration = Duration::from_mins(1);

#[derive(Clone)]
struct Turn {
    /// Ends when the capture is over, and never while it would still wait for the one before it.
    over: Shared<BoxFuture<'static, ()>>,
    /// Counted from when the capture was asked for, not from when it began.
    released_at: Instant,
}

impl Turn {
    async fn passed(self) {
        // The next one starts either way.
        let _ = timeout_at(self.released_at, self.over).await;
    }
}

/// The line that captures wait in.
#[derive(Default)]
pub struct CaptureOrder {
    last: Mutex<Option<Turn>>,
}

impl CaptureOrder {
    /// `inCaptureOrder(work)`: runs `work` once the capture before it is over. It takes its place in the line
    /// when it is first polled.
    pub async fn run<T>(&self, work: impl Future<Output = T>) -> T {
        let (_ends, ended) = oneshot::channel::<()>();
        let released_at = Instant::now() + CAPTURE_QUEUE_RELEASE;
        let before = {
            let mut last = lock(&self.last);
            let before = last.take();
            let waited_for = before.clone();
            let over = async move {
                if let Some(before) = waited_for {
                    before.passed().await;
                }
                // It only ever closes.
                let _ = ended.await;
            };
            let over = over.boxed().shared();
            *last = Some(Turn { over, released_at });
            before
        };
        if let Some(before) = before {
            before.passed().await;
        }
        work.await
    }
}
