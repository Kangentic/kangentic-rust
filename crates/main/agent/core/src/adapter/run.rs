//! How an adapter's work runs: beside the caller, never on its thread.

use kangentic_agent_common::agent::cli::cli_print::in_current_chat;
use kangentic_analytics::analytics::caught::Caught;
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

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;
    use std::time::Duration;

    use super::*;

    /// A transcript of an agent can be huge. The worker that reads it has one thread, which also answers all else.
    #[tokio::test]
    async fn a_long_read_leaves_the_thread_that_asked_free() {
        let (answered, is_answered) = channel();
        // The read ends once the other question has its answer. The limit only ends a test that failed.
        let long_read = blocking(move || is_answered.recv_timeout(Duration::from_secs(20)).is_ok());
        let other_question = async move { answered.send(()).is_ok() };
        let (read, other) = tokio::join!(long_read, other_question);
        assert!(other, "the read was over before the other question");
        assert!(read.is_ok_and(|is_free| is_free));
    }

    #[tokio::test]
    #[should_panic(expected = "the disk work broke")]
    async fn a_panic_of_the_work_goes_on_in_whoever_waits() {
        unblocked(|| panic!("the disk work broke")).await
    }

    /// At the end of the program its work is called off, and no made-up answer comes.
    #[tokio::test(start_paused = true)]
    async fn work_that_was_called_off_never_answers() {
        let task = tokio::spawn(std::future::pending::<()>());
        task.abort();
        let answer = tokio::time::timeout(Duration::from_secs(60), joined(task)).await;
        assert!(answer.is_err());
    }
}
