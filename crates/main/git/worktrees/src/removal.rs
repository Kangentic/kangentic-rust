//! Removing a worktree, or setting it aside first.

pub(super) mod link_check;
pub mod project_checkouts;
pub mod project_ownership;
pub mod removal_block;
pub(super) mod remove_folder_within_budget;
pub mod removed_worktrees;
pub mod rm_with_retry;
pub mod worktree_removal;
