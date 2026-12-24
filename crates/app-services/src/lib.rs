//! What the handlers of the app's messages share: `src/main/ipc/helpers/` of the original.
//!
//! **One thread.** Like `kangentic-workflow-core` and `kangentic-automations`, nothing here is `Send`: the original
//! relies on nothing coming between two lines unless there is an `await` between them.
//!
//! **What another part of the app does** is a trait, in [`app`] or beside what asks it.

pub mod agent_spawn;
pub mod app;
pub mod attachment_open;
pub mod auto_command_outcome;
pub mod automation_agent_deps;
pub mod automation_failures;
pub mod automation_run_again;
pub mod background_call_sink;
pub mod clipboard_image;
pub mod column_run_groups;
pub mod command_terminal_background_session;
pub mod command_terminal_browser;
pub mod command_terminal_history;
pub mod command_terminal_leftovers;
pub mod default_base_branch;
pub mod directory_occupant;
pub mod exit_message_carry;
pub mod exit_message_delivery;
pub mod hide_project;
pub mod idle_pause_lift;
pub mod idle_restart;
pub mod leftover_process_reports;
pub mod live_session_fate;
pub mod mcp_connection_watch;
pub mod move_ends_agent;
mod node_errors;
pub mod open_path;
pub mod owed_message_delivery;
pub mod paste_error_message;
pub mod pending_conversation_expired;
pub mod picker_start_folder;
pub mod plan_exit_target;
pub mod program_update_sessions;
pub mod project_create;
pub mod project_entry_search;
pub mod project_folder_removal;
pub mod project_list_changed;
pub mod project_repos;
pub mod project_setup;
pub mod queue_snapshot;
pub mod reap_verdict;
pub mod recovery_report;
pub mod remote_command_terminals;
pub mod resume_miss;
pub mod session_captures;
pub mod session_file_delivery;
pub mod session_folders;
pub mod spare_worktrees;
pub mod spawn_failure;
pub mod task_cleanup;
pub mod task_delete;
pub mod task_git;
pub mod task_profile;
pub mod task_report;
pub mod task_report_assemble;
pub mod task_running_work;
mod task_update;
pub mod task_windows;
pub mod task_write_announce;
pub mod tool_breakdown_repair;
pub mod worktree_setup_error;

#[cfg(test)]
mod tests;

use std::task::{Context, Waker};

use futures_util::FutureExt;
use kangentic_workflow_core::agent_app::Background;

/// Runs work that nobody waits for. As with a call of an `async` function, what comes before the first wait
/// happens now.
pub(crate) fn detach(background: &dyn Background, work: impl Future<Output = ()> + 'static) {
    let mut work = work.boxed_local();
    let mut now = Context::from_waker(Waker::noop());
    // Whoever runs it polls it again, which is when its first wait learns whom to wake.
    if work.poll_unpin(&mut now).is_pending() {
        background.spawn(work);
    }
}

/// Runs work that blocks, such as a look at the disk, on the threads tokio has for it. It starts at once.
pub(crate) fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> impl Future<Output = T> + Send + 'static {
    let running = tokio::task::spawn_blocking(work);
    async move {
        match running.await {
            Ok(value) => value,
            // Only a runtime that is shutting down cancels it, and then nothing waits here for long.
            Err(error) if error.is_cancelled() => std::future::pending().await,
            Err(error) => std::panic::resume_unwind(error.into_panic()),
        }
    }
}
