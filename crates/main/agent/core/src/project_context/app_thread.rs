//! The way from the server, which answers on any thread, to the one thread the app's own parts live on.

use futures_util::future::{BoxFuture, LocalBoxFuture};
use kangentic_agent_mcp_http::error::ToolError;
use tokio::sync::{mpsc, oneshot};

use super::ContextApp;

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
        while let Some(work) = self.0.recv().await {
            app.background.spawn(work(&app));
        }
    }
}
