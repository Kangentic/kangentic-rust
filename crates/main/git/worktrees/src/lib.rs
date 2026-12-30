//! The worktrees of a project's tasks.
//!
//! [`Worktrees`] holds what the original keeps for the whole app, and most of what this crate does is a method
//! of it. The app makes one and hands it around. What another crate owns, and what reaches outside, comes in
//! through [`worktrees::WorktreesParts`].
//!
//! Removing a folder is the risk here. [`link_check`] decides what may be entered, and nothing in this crate
//! deletes a tree in another way than through it.

pub mod disk;
pub mod error;
pub mod git_fetch_scheduler;
pub mod git_queue;
pub mod git_remotes;
mod link_check;
pub mod local_only_commits;
mod node_modules_link;
pub mod only_git;
pub mod project_ownership;
pub mod remote_git_probe;
pub mod remote_presence;
pub mod remote_worktree;
mod remove_folder_within_budget;
pub mod removed_worktrees;
pub mod rm_with_retry;
pub mod run_init_script;
pub mod search_core;
pub mod spare_worktree;
pub mod sparse_exclusion;
pub mod task_changes;
pub mod work_state;
pub mod worktree_add;
pub mod worktree_creation_registry;
mod worktree_links;
pub mod worktree_list;
pub mod worktree_manager;
pub mod worktree_porcelain;
pub mod worktree_removal;
pub mod worktree_task_mark;
pub mod worktrees;

/// The files a worktree gets a copy of.
pub mod worktree_copy {
    pub mod copy_entries;
    pub mod entry_path;
    pub mod worktree_copies_here;
    pub mod worktree_copy_client;
    pub mod worktree_copy_worker;
}

#[cfg(test)]
mod test_support;

pub use error::WorktreeError;
pub use worktrees::{Worktrees, WorktreesParts};
