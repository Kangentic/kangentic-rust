//! The last third of the app's messages, the notices of the system, and how every message is registered.
//!
//! **A message is a method,** as in `kangentic-ipc-task-handlers`: each file of the original has a struct here, and
//! the comment of a method gives the message's name in `IPC`.
//!
//! **One thread.** The messages run on one, and most of what is here is not `Send`. The original relies on nothing
//! coming between two lines unless there is an `await` between them.
//!
//! **What another part of the app does** is a trait, in [`app`] or beside what asks it.

pub mod accounts;
pub mod app;
pub mod attachment_open;
pub mod attachments;
pub mod backlog;
pub mod board;
pub mod browser;
pub mod command_terminals;
pub mod i18n;
pub mod issue_links;
pub mod main_thread;
pub mod notifications;
pub mod project_boards;
pub mod register_all;
pub mod sessions;
pub mod tasks;

// The tests share stand-ins with this crate, which look for its modules here.
#[cfg(test)]
use kangentic_ipc_task_lifecycle::{cleanup, projects};
#[cfg(test)]
mod tests;

#[cfg(test)]
use register_all::detached::detach;
