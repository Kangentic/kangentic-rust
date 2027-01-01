//! What the screens ask of the app about tasks, projects and files: a third of `src/main/ipc/handlers/`.
//!
//! **A message is a method.** Each file of the original has a struct here, and each message it registers is a method
//! whose comment gives the message's name in `IPC`. The crate of the messages connects the names to them.
//!
//! **One thread.** As in `kangentic-ipc-task-lifecycle`, nothing here is `Send`: the original relies on nothing coming
//! between two lines unless there is an `await` between them.
//!
//! **What another part of the app does** is a trait, in [`app`] or beside what asks it.

pub mod app;
pub mod git;
pub mod leftover_processes;
pub mod local_artifacts;
pub mod mcp_server;
pub mod metrics_snapshot_timer;
pub mod mobile_bridge;
pub mod monitor;
pub mod pop_out;
pub mod projects;
pub mod search;
pub mod sessions;
pub mod task_move;

// The tests share stand-ins with this crate, which look for its modules here.
#[cfg(test)]
use kangentic_ipc_task_lifecycle::{agents, cleanup, messages};
#[cfg(test)]
mod tests;
