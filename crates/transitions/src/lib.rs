//! What moving a card does to its agent: which session it gets, how it starts, and what is sent to it.
//!
//! Each module is one file of `src/main/transition-engine/`. What another crate still has to bring is a trait or
//! a closure in the module that needs it, and `open` in `Cargo.toml` lists those names.

pub mod agent;
pub mod agent_cwd;
pub mod agent_resolver;
pub mod cleanup_outside;
pub mod cleanup_worktrees;
pub mod column_capacity;
pub mod column_strategy;
pub mod early_agent;
pub mod expired_recap_sources;
pub mod held_pause;
pub mod injection_plan;
pub mod keystrokes;
pub mod main_thread;
pub mod orphan_worktree_facts;
pub mod owed_messages;
pub mod owed_queued_prompt;
pub mod paint_give_up;
pub mod project_rows;
pub mod resource_cleanup;
pub mod resume_conversation_guard;
pub mod resume_cwd_migration;
pub mod resume_id_reconcile;
pub mod resume_prompt_delivery;
pub mod return_recap;
pub mod session_disk;
pub mod session_isolation;
pub mod session_lifecycle;
pub mod session_paths;
pub mod spawn_intent;
pub mod spawn_preamble;
pub mod spawn_progress;
mod task_update;
pub mod terminal_submit_scheduler;
pub mod transition_engine;
pub mod turn_completion;

use kangentic_shared_types::{OrUnknown, PermissionMode};

/// A permission mode as a row holds it.
pub type StoredMode = OrUnknown<PermissionMode>;

/// `id.slice(0, 8)`, how a log line names a task, a project or a session.
pub(crate) fn short(id: &str) -> &str {
    kangentic_shared_domain::js::first_units(id, 8)
}

/// The text, unless it is empty. JavaScript takes an empty one for none.
pub(crate) fn given(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}
