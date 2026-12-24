//! Work that must not overlap.

use std::sync::{Mutex, MutexGuard, PoisonError};

use tokio::sync::oneshot;

use crate::error::BoardError;

/// Locks, also after a thread panicked while it held the lock.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs work one piece at a time, in the order it was handed over.
///
/// A piece runs to its end even when nobody waits for it any more. A new token has to reach the disk
/// also when the window that asked for it is gone.
#[derive(Debug, Default)]
pub struct InOrder {
    last: Mutex<Option<oneshot::Receiver<()>>>,
}

impl InOrder {
    /// Hands over the next piece. Its place in the order is taken here, before the future is awaited.
    ///
    /// The future fails when the work panicked or the app is ending.
    pub fn run<T: Send + 'static>(
        &self,
        work: impl Future<Output = Result<T, BoardError>> + Send + 'static,
    ) -> impl Future<Output = Result<T, BoardError>> + Send + 'static {
        let (done, finished) = oneshot::channel::<()>();
        let before = lock(&self.last).replace(finished);
        let running = tokio::spawn(async move {
            if let Some(before) = before {
                // It ends when the other side is dropped, whatever became of that work.
                let _ = before.await;
            }
            let result = work.await;
            drop(done);
            result
        });
        async move { running.await.unwrap_or_else(|error| Err(unfinished(&error))) }
    }
}

/// Runs work that blocks on a thread that may wait.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, BoardError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| unfinished(&error))
}

pub(crate) fn unfinished(error: &tokio::task::JoinError) -> BoardError {
    BoardError::Other(format!("the work did not finish: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Duration;

    #[tokio::test(start_paused = true)]
    async fn keeps_the_order_past_a_failure_and_a_caller_that_left() {
        let (queue, seen) = (InOrder::default(), Arc::new(Mutex::new(Vec::new())));
        let work = |name: &'static str, delay: u64, result: Result<(), BoardError>| {
            let seen = seen.clone();
            queue.run(async move {
                tokio::time::sleep(Duration::from_millis(delay)).await;
                lock(&seen).push(name);
                result
            })
        };
        let failing = work("first", 50, Err(BoardError::refusal("no")));
        drop(work("dropped", 20, Ok(())));
        let last = work("last", 0, Ok(()));
        assert_eq!(last.await, Ok(()));
        assert_eq!(failing.await, Err(BoardError::refusal("no")));
        assert_eq!(*lock(&seen), ["first", "dropped", "last"]);
    }
}
