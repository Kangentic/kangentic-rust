//! One hidden page at a time, because ten at once made Chromium fail some of them.

use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, Shared};
use tokio::sync::oneshot;
use tokio::time::{Instant, timeout_at};

use crate::lock;

/// How long a capture that never ends holds up the next one, counted from when it began.
pub const CAPTURE_QUEUE_RELEASE: Duration = Duration::from_mins(1);

/// Ends when the capture is over or has run for too long, and never while it would still wait for the one before it.
type Turn = Shared<BoxFuture<'static, ()>>;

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
        // A line that counts from the ask runs out of time while it waits, and then draws all at once.
        let began = Arc::<OnceLock<Instant>>::default();
        let before = {
            let mut last = lock(&self.last);
            let before = last.take();
            let (waited_for, began) = (before.clone(), Arc::clone(&began));
            let over = async move {
                if let Some(before) = waited_for {
                    before.await;
                }
                let began = *began.get_or_init(Instant::now);
                // It only ever closes, and the next one starts either way.
                let _ = timeout_at(began + CAPTURE_QUEUE_RELEASE, ended).await;
            };
            *last = Some(over.boxed().shared());
            before
        };
        if let Some(before) = before {
            before.await;
        }
        began.get_or_init(Instant::now);
        work.await
    }
}
