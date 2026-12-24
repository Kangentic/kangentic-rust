//! How an adapter's work runs: beside the caller, never on its thread.

use kangentic_agent_common::agent::cli_print::in_current_chat;
use kangentic_analytics_push::analytics::caught::Caught;
use tokio::task::{JoinHandle, spawn_blocking};

use super::errors::Failure;
use super::types::Asked;

/// What a task gives. Its panic goes on here.
async fn joined<T>(task: JoinHandle<T>) -> T {
    match task.await {
        Ok(value) => value,
        Err(error) => match error.try_into_panic() {
            Ok(panic) => std::panic::resume_unwind(panic),
            // The runtime is shutting down, so nothing waits for this any more.
            Err(_) => std::future::pending().await,
        },
    }
}

/// Runs work that reads or writes the disk on a thread for it, and waits.
pub(crate) async fn unblocked<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    joined(spawn_blocking(work)).await
}

/// Work that reads or writes the disk, and cannot fail.
pub(super) fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Asked<T> {
    Box::pin(async move { Ok(unblocked(work).await) })
}

/// Work that waits, and cannot fail.
pub(super) fn waits<T: Send + 'static>(work: impl Future<Output = T> + Send + 'static) -> Asked<T> {
    Box::pin(async move { Ok(work.await) })
}

/// An answer that is there already.
pub(super) fn ready<T: Send + 'static>(answer: T) -> Asked<T> {
    Box::pin(std::future::ready(Ok(answer)))
}

/// Work that waits, and may fail.
pub(super) fn may_fail<T: Send + 'static, Error: Failure>(
    work: impl Future<Output = Result<T, Error>> + Send + 'static,
) -> Asked<T> {
    Box::pin(async move { work.await.map_err(|error| error.caught()) })
}

/// A run of a CLI, in a task of its own: a promise goes on when nobody waits for it, and the end of the run also
/// removes its files. It belongs to the chat that asked.
pub(super) fn runs_on<T: Send + 'static, Error: Failure>(
    work: impl Future<Output = Result<T, Error>> + Send + 'static,
) -> Asked<T> {
    Box::pin(async move {
        let work = async move { work.await.map_err(|error| error.caught()) };
        let answer: Result<T, Caught> = joined(tokio::spawn(in_current_chat(work))).await;
        answer
    })
}
