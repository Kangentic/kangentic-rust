//! Removing a worktree, or setting it aside first.

mod access_rules;
pub(super) mod link_check;
pub mod project_checkouts;
pub mod project_ownership;
pub mod refused_copies;
pub mod removal_block;
pub(super) mod remove_folder_within_budget;
pub mod removed_worktrees;
pub mod rm_with_retry;
pub mod worktree_removal;
