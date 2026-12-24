//! `sparse-exclusion.ts`: the folder a worktree is checked out without. The agent finds its commands in the
//! project.

/// `WORKTREE_EXCLUDED_DIRECTORY`
pub const WORKTREE_EXCLUDED_DIRECTORY: &str = ".claude/commands/";

/// `WORKTREE_SPARSE_PATTERNS`
pub const WORKTREE_SPARSE_PATTERNS: [&str; 2] = ["/*", "!/.claude/commands/"];
