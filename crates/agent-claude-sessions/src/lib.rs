//! The second half of the Claude adapter, the Kilo and Ollama adapters, and the user's own notification sounds.
//!
//! Each module is one file of the original, under the folder of its agent. [`adapter`] is what the app hands an
//! adapter.
//!
//! A function that reads the disk blocks, as in `kangentic-agent-launch`. Async code runs it on tokio's threads
//! for blocking work.

pub mod adapter;
pub mod claude;
pub mod custom_sound;
pub mod kilo;
pub mod ollama;

use std::sync::{Mutex, MutexGuard, PoisonError};

use kangentic_agent_common::js_regex::JsRegex;

/// The value behind a lock. A panic elsewhere leaves it whole, because nothing here panics halfway a change.
fn held<T>(state: &Mutex<T>) -> MutexGuard<'_, T> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Does work that waits for the disk on a thread for that.
async fn blocking<Answer: Send + 'static>(work: impl FnOnce() -> Answer + Send + 'static) -> Answer {
    match tokio::task::spawn_blocking(work).await {
        Ok(answer) => answer,
        // The runtime ends before the work began, and with it this wait.
        Err(failure) if failure.is_cancelled() => std::future::pending().await,
        Err(failure) => std::panic::resume_unwind(failure.into_panic()),
    }
}

/// A pattern of the original, made once.
macro_rules! pattern {
    ($name:ident, $source:expr) => {
        pattern!($name, $source, "");
    };
    ($name:ident, $source:expr, $flags:expr) => {
        static $name: std::sync::LazyLock<$crate::Pattern> =
            std::sync::LazyLock::new(|| $crate::Pattern::new($source, $flags));
    };
}
use pattern;

type Pattern = JsRegex;
