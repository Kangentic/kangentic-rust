//! One hidden page at a time: ten at once made Chromium fail some of them.

use std::sync::Mutex;
use std::time::Duration;

use tokio::sync::oneshot;
use tokio::time::{Instant, timeout_at};

use crate::lock;

/// How long a capture that never ends holds up the next one.
pub const CAPTURE_QUEUE_RELEASE: Duration = Duration::from_mins(1);

struct Turn {
    /// Closed when the capture is over.
    ended: oneshot::Receiver<()>,
    /// Counted from when the capture was asked for, not from when it began.
    released_at: Instant,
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
        let (_ends, ended) = oneshot::channel();
        let released_at = Instant::now() + CAPTURE_QUEUE_RELEASE;
        let before = lock(&self.last).replace(Turn { ended, released_at });
        if let Some(before) = before {
            let _ = timeout_at(before.released_at, before.ended).await;
        }
        work.await
    }
}
