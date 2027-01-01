//! Running git, and what the app reads with it: status, diffs, blame, history, branches and line counts.
//!
//! Each module is one file of `src/main/git/`. A function
//! that reads `process.platform` in the original takes a [`kangentic_agent_common::Platform`].

pub mod diff;
pub mod error;
pub mod git;
pub mod history;
pub mod process;
#[cfg(test)]
mod test_log;
#[cfg(test)]
mod test_support;
pub mod worktree;

pub use error::GitError;
pub use git::{Git, GitParts};
