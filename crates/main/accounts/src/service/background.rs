//! Work the original starts and leaves to itself: a chain of promises, and a timer.

use std::future::Future;
use std::sync::{Mutex, PoisonError};
use std::task::{Context, Poll, Waker};

use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use kangentic_agent_common::SharedAnswer;
use kangentic_config::outside::Later;
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use tokio::task::AbortHandle;

/// Starts work that runs whether or not anybody waits for its answer. The answer never comes when the work panics.
pub(crate) fn begin<T: Send + 'static>(
    runtime: &Handle,
    work: impl Future<Output = T> + Send + 'static,
) -> Later<T> {
    let (answer, answered) = oneshot::channel();
    runtime.spawn(async move {
        // Nobody has to wait for the answer.
        let _unheard = answer.send(work.await);
    });
    wait_for(answered)
}

/// Like [`begin`], but the work runs up to its first wait before this returns, as an `async` function of the
/// original does. So the caller holds no lock the work takes.
pub(crate) fn begin_at_once<T: Send + 'static>(
    runtime: &Handle,
    work: impl Future<Output = T> + Send + 'static,
) -> Later<T> {
    let mut work = Box::pin(work);
    let _entered = runtime.enter();
    // Polled again by the task, which is the one that is woken.
    match work.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(answer) => Box::pin(std::future::ready(answer)),
        Poll::Pending => begin(runtime, work),
    }
}

fn wait_for<T: Send + 'static>(answered: oneshot::Receiver<T>) -> Later<T> {
    Box::pin(async move {
        match answered.await {
            Ok(value) => value,
            Err(_) => std::future::pending().await,
        }
    })
}

/// Runs one piece of work after another, in the order they were asked for. Each runs whether or not anybody
/// waits for it.
pub(crate) struct SerialQueue {
    runtime: Handle,
    /// The end of the last piece asked for.
    tail: Mutex<SharedAnswer<()>>,
}

impl SerialQueue {
    pub(crate) fn new(runtime: Handle) -> Self {
        Self {
            runtime,
            tail: Mutex::new(std::future::ready(()).boxed().shared()),
        }
    }

    /// Asks for a piece of work. The answer never comes when the work panics, and the next piece runs all the same.
    pub(crate) fn run<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> Later<T> {
        let (answer, answered) = oneshot::channel();
        let mut tail = self.tail.lock().unwrap_or_else(PoisonError::into_inner);
        let before = tail.clone();
        let running = self.runtime.spawn(async move {
            before.await;
            // Nobody has to wait for the answer.
            let _unheard = answer.send(work.await);
        });
        let end: BoxFuture<'static, ()> = Box::pin(async move {
            let _panicked = running.await;
        });
        *tail = end.shared();
        drop(tail);
        wait_for(answered)
    }

    /// The end of all that was asked for so far.
    pub(crate) fn idle(&self) -> SharedAnswer<()> {
        self.tail
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// A task that ends when this is dropped.
pub(crate) struct Timer(AbortHandle);

impl Timer {
    pub(crate) fn start(runtime: &Handle, work: impl Future<Output = ()> + Send + 'static) -> Self {
        Self(runtime.spawn(work).abort_handle())
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[tokio::test(flavor = "multi_thread")]
    async fn runs_in_the_order_asked_for_with_nobody_waiting() {
        let queue = SerialQueue::new(Handle::current());
        let ran = Arc::new(Mutex::new(Vec::new()));
        for number in 0..200 {
            let ran = Arc::clone(&ran);
            drop(queue.run(async move {
                tokio::task::yield_now().await;
                ran.lock().unwrap().push(number);
            }));
        }
        queue.idle().await;
        assert_eq!(*ran.lock().unwrap(), (0..200).collect::<Vec<_>>());
        assert_eq!(queue.run(async { 7 }).await, 7);
    }

    #[tokio::test(start_paused = true)]
    async fn never_answers_for_work_that_panicked() {
        let answer = begin::<()>(&Handle::current(), async { panic!("a piece of work") });
        let waited = tokio::time::timeout(std::time::Duration::from_mins(1), answer).await;
        assert!(waited.is_err());
    }

    #[tokio::test]
    async fn goes_on_after_a_piece_that_panics() {
        let queue = SerialQueue::new(Handle::current());
        drop(queue.run(async { panic!("a piece of work") }));
        assert_eq!(queue.run(async { 7 }).await, 7);
    }
}
