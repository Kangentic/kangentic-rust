//! The process that owns every terminal, and the ports terminals talk through.
//!
//! - [`protocol`] is what the app and the terminal host say to each other.
//! - [`client`] is what the app starts and drives terminals with, and [`host_transport`] keeps the host running for it.
//! - [`host_link`] is what the two processes say over `core-link`, and [`entry`] is the host itself.
//! - [`request_errors`], [`scheduling_gap`] and [`report`] are what the app makes of a host that does not answer.
//! - [`handled_errors`], [`processes`] and [`shutdown_wait`] run in the host.
//! - [`core`](mod@core) has the terminals of every session, and reads what they print.
//! - [`system_terminals`] starts a real terminal.
//! - [`spawn`] starts the programs that need no terminal.
//! - [`transcripts`] writes what each session prints to the database of its project.
//! - [`dev_ports`] gives each task a port of its own for its development server.
//!
//! The host is a process of its own, so a busy app never holds up a terminal, and a terminal that prints a lot
//! never holds up the app.

pub mod client;
pub mod core;
pub mod dev_ports;
pub mod entry;
pub mod handled_errors;
pub mod host_link;
pub mod host_transport;
pub mod processes;
pub mod protocol;
pub mod report;
pub mod request_errors;
pub mod scheduling_gap;
pub mod shutdown_wait;
pub mod spawn;
pub mod system_terminals;
#[cfg(test)]
mod test_log;
pub mod transcripts;
mod words;
pub mod worker_thread;

use std::sync::{Mutex, MutexGuard, PoisonError};

/// Locks also after a panic elsewhere: every value behind a lock here is whole between two statements.
pub(crate) fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
