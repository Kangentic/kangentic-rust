//! The worktrees of a project's tasks.
//!
//! [`Worktrees`] holds what the original keeps for the whole app, and most of what this crate does is a method
//! of it. The app makes one and hands it around. What another crate owns, and what reaches outside, comes in
//! through [`worktrees::WorktreesParts`].
//!
//! Removing a folder is the risk here. [`removal::link_check`] decides what may be entered, and nothing in this crate
//! deletes a tree in another way than through it.

pub mod create;
pub mod disk;
pub mod error;
pub mod git;
pub mod removal;
pub mod state;
pub mod worktree_manager;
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
