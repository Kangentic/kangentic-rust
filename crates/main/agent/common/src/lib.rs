//! What every agent adapter shares, first half: finding an agent's CLI, building the command that starts it,
//! its hooks, one-shot runs of it, and the processes heavy work runs in.
//!
//! Each module below is one file of the original, under the folder it is in there. What reaches outside goes
//! through a trait, such as [`files::Files`] for the disk.
//!
//! The original reads `process.platform`. A function here takes a [`Platform`], and the app passes
//! [`Platform::current`].

pub mod agent;
pub mod clock;
pub mod elsewhere;
pub mod files;
pub mod js_regex;
mod json;
pub mod node_path;
pub mod platform;
pub mod process;
pub mod shared;
pub mod telemetry;
pub mod terminal_links;
pub mod text_decoder;
mod text_enum;
pub mod utility_process;

pub use platform::Platform;

use std::sync::{Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, Shared};

/// The value behind a lock. A panic elsewhere leaves it whole, because nothing here panics halfway a change.
pub(crate) fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// [`lock`] for a value many read.
pub(crate) fn read<T>(value: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    value.read().unwrap_or_else(PoisonError::into_inner)
}

/// [`lock`] for a value many read, to change it.
pub(crate) fn write<T>(value: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    value.write().unwrap_or_else(PoisonError::into_inner)
}

/// An answer every caller can wait for, as a promise that is kept.
pub type SharedAnswer<T> = Shared<BoxFuture<'static, T>>;

/// Starts the work, which goes on when nobody waits for it. Has to be called inside a tokio runtime.
pub(crate) fn share<T: Clone + Send + Sync + 'static>(
    work: impl Future<Output = T> + Send + 'static,
) -> SharedAnswer<T> {
    let answer = work.boxed().shared();
    tokio::spawn(answer.clone());
    answer
}

/// Runs work that blocks, such as a look at the disk, on tokio's threads for it. It starts at once.
pub fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> impl Future<Output = T> + Send + 'static {
    let running = tokio::task::spawn_blocking(work);
    async move {
        match running.await {
            Ok(value) => value,
            // Only a runtime that is shutting down cancels it, and then nothing waits here for long.
            Err(error) if error.is_cancelled() => std::future::pending().await,
            Err(error) => std::panic::resume_unwind(error.into_panic()),
        }
    }
}

/// A pattern of the original, which is a constant.
pub(crate) fn pattern(source: &str) -> regex::Regex {
    #[expect(
        clippy::expect_used,
        reason = "the patterns are constants, and the tests use every one"
    )]
    regex::Regex::new(source).expect("a pattern in the source is valid")
}

#[cfg(test)]
mod tests {
    use super::blocking;

    #[tokio::test]
    async fn hands_the_failure_of_blocking_work_to_whoever_waits_for_it() {
        let waiting = tokio::spawn(blocking(|| -> () { panic!("the disk said no") }));
        assert!(waiting.await.unwrap_err().is_panic());
    }
}
