//! Which processes belong to a task, by the tag every terminal of the task hands down.
//!
//! - [`tag`] names the tag, and [`scan`] says what one look at the computer's processes gives.
//! - [`readers`] take that look, one for each system.
//! - [`plan`] decides which processes one scan lets a finished task stop. It is the only place that
//!   decides it.
//! - [`census`] adds up the memory, and [`probe`] finds what a paused task still runs.
//! - [`reap`] carries the plan out: it asks, waits, forces what is left, and reports.
//! - [`wsl`] does the same inside WSL, with a script.
//!
//! **Everything here blocks,** so a caller on an async runtime runs it on a blocking thread. The original
//! awaited to keep its one thread free, and stopped every few processes to let terminals through. A
//! thread of its own needs neither.
//!
//! **The environment and the command line of a process never leave its reader.** Both can hold a secret.
//! Only the tag's value and a short label come out.

pub mod census;
pub mod connections;
pub mod directories;
pub mod label;
pub mod paths;
pub mod plan;
pub mod probe;
pub mod readers;
pub mod reap;
pub mod scan;
pub mod tag;
pub mod wsl;
