//! Every program the host starts for the app, except the terminals themselves.
//!
//! [`worker_service`] hands them to a thread of their own ([`worker`]), because a slow start would hold up what
//! somebody types. [`service`] is what both that and the way without a worker do.

pub mod cli_runs;
pub mod exec;
pub mod own_executable;
pub mod service;
pub mod starter;
#[cfg(test)]
pub(crate) mod testing;
pub mod worker;
pub mod worker_service;
