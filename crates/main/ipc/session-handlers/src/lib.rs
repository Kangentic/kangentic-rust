//! What the screens ask of the app about sessions and tasks.
//!
//! **A message is a method.** Each file of the original's `src/main/ipc/handlers/` has a struct here, and each
//! message it registers is a method whose comment gives the message's name in `IPC`. The crate of the messages
//! connects the names to them.
//!
//! **One thread.** Like `kangentic-ipc-helpers`, nothing here is `Send`: the original relies on nothing coming
//! between two lines unless there is an `await` between them.
//!
//! **What another part of the app does** is a trait, in [`app`] or beside what asks it.

pub mod app;
pub mod app_thread;
pub mod sessions;
pub mod shell_pane;
pub mod ssh_hosts;
pub mod system;
pub mod task_archive;
pub mod task_branch;
pub mod task_crud;
pub mod task_parts;
pub mod transcription;
pub mod transcripts;
pub mod usage_stats;
pub mod workflows;

// The tests share stand-ins with this crate, which look for its modules here.
#[cfg(test)]
use kangentic_ipc_helpers::{project_repos, task_cleanup};
#[cfg(test)]
#[path = "../../../boards/shared/src/testing_log.rs"]
mod testing_log;
#[cfg(test)]
mod tests;
