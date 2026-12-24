//! Projects and agents on a remote host over SSH: this computer's side, above the link of
//! `kangentic-remote-link`. And [`workflow_engine_core`], the rules that start a workflow's tasks.
//!
//! Each module is one file of the original's `src/main/remote/`. What reaches outside goes through a trait
//! or a closure: [`disk::Disk`] for this computer's files, [`report::Reporter`] for error reports.
//!
//! What starts a timer or work of its own has to be called inside a tokio runtime.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub mod connect_retry;
pub mod disk;
pub mod error;
pub mod host_routes;
pub mod host_status;
pub mod install_identity;
pub mod program_update_scripts;
pub mod record_host;
pub mod report;
pub mod ssh_client;
pub mod ssh_config_hosts;
mod timers;
pub mod workflow_engine_core;

pub use kangentic_remote_link::connection::Clock;

/// Where a line for the log goes.
pub type Log = Arc<dyn Fn(&str) + Send + Sync>;

/// Lock a mutex. A panic under it is the panic's own problem: nothing here leaves half a change behind.
pub(crate) fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
