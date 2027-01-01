//! What moving a card does to its agent: which session it gets, how it starts, and what is sent to it.
//!
//! Each module is one file of `src/main/transition-engine/`. What another crate still has to bring is a trait or
//! a closure in the module that needs it, and `open` in `Cargo.toml` lists those names.

pub mod agent;
pub mod cleanup;
pub mod main_thread;
pub mod messages;
pub mod project_rows;
pub mod resume;
pub mod sessions;
pub mod spawn;
pub mod transition_engine;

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
