//! Work that goes on when nobody waits for it any more, as every promise does.

use std::fmt;
use std::pin::{Pin, pin};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use futures_util::future::{Either, LocalBoxFuture, select};
use kangentic_activity_tracking::Timers;
use kangentic_workflows::agent::agent_app::Background;
use tokio::sync::oneshot;

use crate::runner::abort::AbortSignal;

/// Waits for work that runs on its own. Dropping it ends the wait and not the work.
pub struct Started<T>(oneshot::Receiver<T>);

impl<T: 'static> Started<T> {
    /// Does what the work does before its first wait now, as the call of an `async` function does.
    pub(crate) fn new(
        background: &dyn Background,
        work: impl Future<Output = T> + 'static,
    ) -> Self {
        let (sender, receiver) = oneshot::channel();
        let mut work: LocalBoxFuture<'static, ()> = Box::pin(async move {
            // Nobody has to wait for the answer.
            let _ = sender.send(work.await);
        });
        // The background polls it again when it takes it, so no wake-up is lost here.
        let mut context = Context::from_waker(Waker::noop());
        if work.as_mut().poll(&mut context).is_pending() {
            background.spawn(work);
        }
        Self(receiver)
    }

    /// `untilAborted(work, signal)`: the answer, or `None` when the signal stopped the wait for it.
    pub(crate) async fn until_aborted(self, signal: &AbortSignal) -> Option<T> {
        if signal.is_aborted() {
            return None;
        }
        match select(self, pin!(signal.aborted())).await {
            Either::Left((answer, _)) => Some(answer),
            Either::Right(_) => None,
        }
    }
}

impl<T> Future for Started<T> {
    type Output = T;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<T> {
        match Pin::new(&mut self.0).poll(context) {
            Poll::Ready(Ok(answer)) => Poll::Ready(answer),
            // The work was dropped with the app, so there is no answer to come.
            Poll::Ready(Err(_)) | Poll::Pending => Poll::Pending,
        }
    }
}

impl<T> fmt::Debug for Started<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Started").finish_non_exhaustive()
    }
}

/// The delay `setTimeout` makes of a number: whole milliseconds, and 1 for one that is not from 1 to 2^31 - 1.
pub(crate) fn timer_delay(milliseconds: f64) -> Duration {
    if !(1.0..=2_147_483_647.0).contains(&milliseconds) {
        return Duration::from_millis(1);
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "in the range of an u32"
    )]
    Duration::from_millis(milliseconds as u64)
}

/// `setTimeout` as something to wait for. It counts from the call on.
pub(crate) fn sleep(timers: &Timers, milliseconds: f64) -> impl Future<Output = ()> + use<> {
    let (sender, over) = oneshot::channel();
    timers.after(timer_delay(milliseconds), move || {
        // Nobody has to wait any more.
        let _ = sender.send(());
    });
    async move {
        if over.await.is_err() {
            // The timers went with the app, so the time never comes.
            std::future::pending::<()>().await;
        }
    }
}
