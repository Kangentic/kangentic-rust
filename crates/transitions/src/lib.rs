//! What moving a card does to its agent: which session it gets, how it starts, and what is sent to it.
//!
//! Each module is one file of `src/main/transition-engine/`. What another crate still has to bring is a trait or
//! a closure in the module that needs it, and `open` in `Cargo.toml` lists those names.

pub mod agent_cwd;
pub mod agent_resolver;
pub mod column_capacity;
pub mod column_strategy;
pub mod early_agent;
pub mod held_pause;
pub mod owed_messages;
pub mod owed_queued_prompt;
pub mod paint_give_up;
pub mod session_isolation;
pub mod session_paths;
pub mod spawn_preamble;
mod task_update;

use kangentic_shared_types::{OrUnknown, PermissionMode};

/// A permission mode as a row holds it.
pub type StoredMode = OrUnknown<PermissionMode>;

/// `id.slice(0, 8)`, how a log line names a task, a project or a session.
pub(crate) fn short(id: &str) -> &str {
    kangentic_shared_domain::js::first_units(id, 8)
}
