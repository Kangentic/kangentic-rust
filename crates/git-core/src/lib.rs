//! Running git, and what the app reads with it: status, diffs, blame, history, branches and line counts.
//!
//! Each module is one file of `src/main/git/`. A function that reads `process.platform` in the original takes
//! a [`kangentic_agent_common::Platform`].

pub mod error;
pub mod git_command_error;
pub mod git_quoted_path;
pub mod kangentic_worktree_path;
pub mod push_command;
pub mod task_worktree_folder;
mod text_enum;
pub mod windows_path_budget;
pub mod worktree_errors;
pub mod worktree_folder;

pub use error::GitError;
