//! `worktree-setup-error.ts`: a worktree that could not be made, as the user reads it.

use std::error::Error;

use crate::app::Failure;

/// `WORKTREE_SETUP_FAILED_PREFIX`
pub const WORKTREE_SETUP_FAILED_PREFIX: &str = "Worktree setup failed: ";

/// What `wrapWorktreeSetupError` makes of a failure, which it keeps as its cause.
#[derive(Debug, thiserror::Error)]
#[error("{WORKTREE_SETUP_FAILED_PREFIX}{cause}")]
pub struct WorktreeSetupError {
    cause: Failure,
}

impl WorktreeSetupError {
    /// `wrapWorktreeSetupError`
    #[must_use]
    pub const fn new(cause: Failure) -> Self {
        Self { cause }
    }

    /// What went wrong with the worktree.
    #[must_use]
    pub fn cause(&self) -> &(dyn Error + 'static) {
        &*self.cause
    }
}
