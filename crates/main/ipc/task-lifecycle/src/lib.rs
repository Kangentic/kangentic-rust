//! A task's life, shared by the handlers of the app's messages: its agent starts, its worktree and terminal, its report and its cleanup.
//!
//! **One thread.** Like `kangentic-workflows` and `kangentic-automations`, nothing here is `Send`: the original
//! relies on nothing coming between two lines unless there is an `await` between them.
//!
//! **What another part of the app does** is a trait, in [`app`] or beside what asks it.

pub mod agents;
pub mod app;
pub mod automations;
pub mod cleanup;
pub mod command_terminals;
pub mod files;
pub mod messages;
pub mod projects;
pub mod tasks;
pub mod worktrees;

#[cfg(test)]
mod tests;

use std::task::{Context, Waker};

use futures_util::FutureExt;
use kangentic_workflows::agent::agent_app::Background;

/// Runs work that nobody waits for. As with a call of an `async` function, what comes before the first wait
/// happens now.
pub(crate) fn detach(background: &dyn Background, work: impl Future<Output = ()> + 'static) {
    let mut work = work.boxed_local();
    let mut now = Context::from_waker(Waker::noop());
    // Whoever runs it polls it again, which is when its first wait learns whom to wake.
    if work.poll_unpin(&mut now).is_pending() {
        background.spawn(work);
    }
}

/// Runs work that blocks, such as a look at the disk, on the threads tokio has for it. It starts at once.
pub(crate) fn blocking<T: Send + 'static>(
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
