//! The way from the server, which answers on any thread, to the one thread the app's own parts live on.

use std::future::poll_fn;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::task::Poll;
use std::time::Duration;

use futures_util::future::{BoxFuture, LocalBoxFuture};
use kangentic_agent_mcp_http::error::ToolError;
use tokio::sync::{mpsc, oneshot};
use tokio::task::yield_now;
use tokio::time::Instant;

use super::ContextApp;

/// How long commands may begin one after the other before the thread looks at what else waits, such as a message of the
/// page. Commands of one turn share the look at a project's folder, so it does not end after each one.
const LONGEST_TURN: Duration = Duration::from_millis(10);

type Work = Box<dyn FnOnce(&ContextApp) -> LocalBoxFuture<'static, ()> + Send>;

/// Hands work to the app's thread.
#[derive(Debug, Clone)]
pub struct AppThread(mpsc::UnboundedSender<Work>);

/// What the app's thread was handed.
#[derive(Debug)]
pub struct AppThreadWork(mpsc::UnboundedReceiver<Work>);

/// Both ends.
#[must_use]
pub fn app_thread() -> (AppThread, AppThreadWork) {
    let (hand, handed) = mpsc::unbounded_channel();
    (AppThread(hand), AppThreadWork(handed))
}

impl AppThread {
    /// Starts work there, in the order of the calls, whether or not anybody waits for the answer. When the app's
    /// thread has ended, or ends before the answer is there, the answer is an error.
    pub(super) fn ask<Answer: Send + 'static>(
        &self,
        start: impl FnOnce(&ContextApp) -> LocalBoxFuture<'static, Result<Answer, ToolError>>
        + Send
        + 'static,
    ) -> BoxFuture<'static, Result<Answer, ToolError>> {
        let (tell, told) = oneshot::channel();
        let work: Work = Box::new(move |app| {
            let working = start(app);
            Box::pin(async move {
                // Nobody waits any more when this fails.
                let _ = tell.send(working.await);
            })
        });
        // Work that is refused is dropped, and `tell` with it.
        let _ = self.0.send(work);
        Box::pin(async move {
            told.await
                .unwrap_or_else(|_| Err(ToolError::refused("Kangentic is closing.".to_owned())))
        })
    }
}

impl AppThreadWork {
    /// Does the work, one beside the other, until nobody can hand over any more. For the app's thread.
    pub async fn serve(mut self, app: ContextApp) {
        while let Some(mut work) = self.0.recv().await {
            let began = Instant::now();
            loop {
                if let Some(rest) = begin(work, &app).await {
                    app.background.spawn(rest);
                }
                if began.elapsed() >= LONGEST_TURN {
                    yield_now().await;
                    break;
                }
                let Ok(next) = self.0.try_recv() else { break };
                work = next;
            }
        }
    }
}

/// Does the first part of the work, and gives back the rest when there is one. Work that panics has written its message to
/// the log, and its caller gets an error. The work after it goes on.
async fn begin(work: Work, app: &ContextApp) -> Option<LocalBoxFuture<'static, ()>> {
    let mut working = catch_unwind(AssertUnwindSafe(|| work(app))).ok()?;
    let polled = poll_fn(|context| {
        let polled = catch_unwind(AssertUnwindSafe(|| working.as_mut().poll(context)));
        Poll::Ready(polled)
    });
    matches!(polled.await, Ok(Poll::Pending)).then_some(working)
}
