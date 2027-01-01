//! Making a worktree, and filling it with what git leaves out.

pub(super) mod node_modules_link;
pub mod run_init_script;
pub mod spare_worktree;
pub mod sparse_exclusion;
pub mod worktree_add;
pub mod worktree_creation_registry;
pub(super) mod worktree_links;
pub mod worktree_task_mark;
