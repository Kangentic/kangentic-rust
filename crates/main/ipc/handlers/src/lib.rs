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
pub mod auto_spawn_reconcile;
pub mod backlog;
pub mod board;
pub mod browser;
pub mod browser_payload;
mod called_off;
pub mod captures;
pub mod command_terminals;
mod detached;
pub mod git_stats_capture;
pub mod i18n;
pub mod ipc_context;
pub mod issue_links;
pub mod main_thread;
pub mod message_failures;
pub mod nothing_yet;
pub mod notifications;
pub mod register_all;
pub mod reported_starts;
pub mod send_to_renderer;
pub mod session_metrics;
pub mod session_reconcile;
pub mod sessions_in_app;
pub mod strategy_propagation;
pub mod task_detail_ownership;
pub mod task_lifecycle_lock;
pub mod task_runtime_override;

// The tests share stand-ins with this crate, which look for its modules here.
#[cfg(test)]
use kangentic_ipc_helpers::{project_repos, task_cleanup};
#[cfg(test)]
mod tests;

#[cfg(test)]
use detached::detach;
