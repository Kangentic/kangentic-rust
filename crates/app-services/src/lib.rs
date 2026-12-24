//! What the handlers of the app's messages share: `src/main/ipc/helpers/` of the original.
//!
//! **One thread.** Like `kangentic-workflow-core` and `kangentic-automations`, nothing here is `Send`: the original
//! relies on nothing coming between two lines unless there is an `await` between them.
//!
//! **What another part of the app does** is a trait, in [`app`] or beside what asks it.

pub mod app;
pub mod attachment_open;
pub mod automation_agent_deps;
pub mod automation_failures;
pub mod background_call_sink;
pub mod clipboard_image;
pub mod default_base_branch;
pub mod hide_project;
pub mod idle_pause_lift;
pub mod idle_restart;
pub mod mcp_connection_watch;
pub mod open_path;
pub mod paste_error_message;
pub mod pending_conversation_expired;
pub mod picker_start_folder;
pub mod project_list_changed;
pub mod project_repos;
pub mod project_setup;
pub mod reap_verdict;
pub mod recovery_report;
pub mod session_captures;
pub mod session_folders;
pub mod task_running_work;
pub mod task_windows;
pub mod task_write_announce;
pub mod worktree_setup_error;

#[cfg(test)]
mod tests;
