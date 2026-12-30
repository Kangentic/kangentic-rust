//! What the screens ask of the app about tasks, projects and files: a third of `src/main/ipc/handlers/`.
//!
//! **A message is a method.** Each file of the original has a struct here, and each message it registers is a method
//! whose comment gives the message's name in `IPC`. The crate of the messages connects the names to them.
//!
//! **One thread.** As in `kangentic-ipc-helpers`, nothing here is `Send`: the original relies on nothing coming
//! between two lines unless there is an `await` between them.
//!
//! **What another part of the app does** is a trait, in [`app`] or beside what asks it.

pub mod agents_in_app;
pub mod app;
pub mod directory_move;
pub mod git_actions;
pub mod git_diff;
pub mod launches;
pub mod launches_in_app;
pub mod leftover_processes;
pub mod local_artifacts;
pub mod mcp_server;
pub mod metrics_snapshot_timer;
pub mod mobile_bridge;
pub mod monitor;
pub mod own_call_turn_wait;
pub mod pop_out;
pub mod project_paused_tasks;
pub mod project_relocate;
pub mod projects;
pub mod search;
pub mod session_grid_persistence;
pub mod session_pause;
pub mod session_resume;
pub mod session_resume_controllers;
pub mod session_resume_for_agent;
pub mod session_resume_on_open;
pub mod session_start;
pub mod session_transcript_path;
pub mod task_move;
pub mod task_move_controllers;

// The tests share stand-ins with this crate, which look for its modules here.
#[cfg(test)]
use kangentic_ipc_helpers::{agent_spawn, owed_message_delivery, project_repos, task_cleanup};
#[cfg(test)]
mod tests;
