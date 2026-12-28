//! Projects and agents on a remote host over SSH: this computer's side, above the link of
//! `kangentic-remote-link`. And [`workflow_engine_core`], the rules that start a workflow's tasks.
//!
//! Each module is one file of the original's `src/main/remote/`. What reaches outside goes through a trait
//! or a closure: [`disk::Disk`] for this computer's files, [`report::Reporter`] for error reports.
//!
//! What starts a timer or work of its own has to be called inside a tokio runtime.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use futures_util::FutureExt;
use kangentic_agent_common::SharedAnswer;
use kangentic_shared_domain::js::first_units;

pub mod connect_retry;
pub mod disk;
pub mod error;
pub mod host_agent_probe;
pub mod host_assets;
pub mod host_attachments;
pub mod host_file_sync;
pub mod host_files;
pub mod host_git;
pub mod host_paths;
pub mod host_router;
pub mod host_routes;
pub mod host_script;
pub mod host_status;
pub mod host_transfer;
pub mod install_identity;
pub mod live_spawn_refusal;
pub mod port_forward_plan;
pub mod program_update;
pub mod program_update_scripts;
pub mod record_host;
pub mod rejoin_sessions;
pub mod remote_board_config;
pub mod remote_host_service;
pub mod remote_hosting;
pub mod remote_launch;
pub mod remote_session_relay;
pub mod remote_worktrees;
pub mod report;
mod script_answer;
pub mod ssh_client;
pub mod ssh_config_hosts;
pub mod ssh_host_admin;
pub mod ssh_key_prompt;
pub mod ssh_setup;
#[cfg(test)]
mod testing;
mod timers;
pub mod workflow_engine_core;

pub use kangentic_remote_link::connection::Clock;

/// Where a line for the log goes.
pub type Log = Arc<dyn Fn(&str) + Send + Sync>;

/// Lock a mutex. A panic under it is the panic's own problem: nothing here leaves half a change behind.
pub(crate) fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The start of an id, for the log: `id.slice(0, 8)`.
pub(crate) fn short_id(id: &str) -> &str {
    first_units(id, 8)
}

/// Starts the work, which goes on when nobody waits for it. Everyone who asks gets the one answer.
pub(crate) fn share<T: Clone + Send + Sync + 'static>(
    work: impl Future<Output = T> + Send + 'static,
) -> SharedAnswer<T> {
    let answer = work.boxed().shared();
    tokio::spawn(answer.clone());
    answer
}

/// Runs an answer nobody waits for yet: up to its first wait now, and the rest on its own.
pub(crate) fn start<T: Clone + Send + Sync + 'static>(answer: &SharedAnswer<T>) {
    let _ = answer.clone().now_or_never();
    tokio::spawn(answer.clone());
}

/// Runs the work up to its first wait now, as a JavaScript async function does. The rest runs once it is
/// waited for.
pub(crate) fn begin<T: Send + 'static>(
    work: impl Future<Output = T> + Send + 'static,
) -> impl Future<Output = T> + Send + 'static {
    let mut work = work.boxed();
    let done = (&mut work).now_or_never();
    async move {
        match done {
            Some(answer) => answer,
            None => work.await,
        }
    }
}

/// Runs work that blocks, such as a look at the disk, on tokio's threads for it. It starts at once.
#[cfg(not(test))]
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

/// In a test the work is done on the spot and its answer comes a few turns later, so that two looks at the
/// disk always end in the order they began.
#[cfg(test)]
pub(crate) fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> impl Future<Output = T> + Send + 'static {
    let value = work();
    async move {
        for _ in 0..4 {
            tokio::task::yield_now().await;
        }
        value
    }
}
