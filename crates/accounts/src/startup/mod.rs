//! Starts the sessions of a project that opens.

mod missing_worktree;
pub mod timing;
mod worktrees;

pub use missing_worktree::{StartupWorktrees, can_recreate_worktree};
