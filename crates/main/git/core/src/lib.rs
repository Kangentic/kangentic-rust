//! Running git, and what the app reads with it: status, diffs, blame, history, branches and line counts.
//!
//! Each module is one file of `src/main/git/`. A function
//! that reads `process.platform` in the original takes a [`kangentic_agent_common::Platform`].

pub mod base_branch;
pub mod base_ref;
pub mod blame;
pub mod branch_adds_nothing;
pub mod branch_summary;
pub mod commit_graph;
pub mod diff_service;
pub mod diff_subscription_registry;
pub mod diff_watcher;
pub mod error;
pub mod fetch_throttle;
pub mod file_history;
pub mod git;
pub mod git_checks;
pub mod git_client;
pub mod git_command_error;
pub mod git_detector;
pub mod git_object_reader;
pub mod git_quoted_path;
pub mod git_read_queue;
pub mod git_spawn;
pub mod git_version;
pub mod git_worktree_report;
pub mod half_made_worktree;
pub mod kangentic_worktree_path;
pub mod line_count;
pub mod push_command;
pub mod ref_reader;
pub mod remote_git;
pub mod repository_config;
pub mod spawn_with_abort;
pub mod task_worktree_folder;
#[cfg(test)]
mod test_log;
#[cfg(test)]
mod test_support;
mod text_enum;
pub mod windows_error_codes;
pub mod windows_path_budget;
pub mod worktree_errors;
pub mod worktree_folder;
pub mod worktree_head;
pub mod zombie_reaper;

pub use error::GitError;
pub use git::{Git, GitParts};
