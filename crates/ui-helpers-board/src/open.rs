//! What this crate needs from parts of the app that are not ported yet. `open` in `Cargo.toml` lists them.
//!
//! The app's stores use this crate, so it never uses them. Each of their answers comes in as a value, a
//! closure or a trait, here or beside the function that takes it.

use kangentic_shared_types::{ActivityState, Session};
use serde::{Deserialize, Serialize};

/// The color and icon of a toast.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ToastVariant {
    Info,
    Error,
}

/// A toast that goes away by itself (`TimedToastInput` in `src/renderer/stores/toast-store.ts`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TimedToastInput {
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub variant: ToastVariant,
    /// Whether the error the toast tells of was sent to error reporting. `None` leaves it out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reported: Option<bool>,
}

/// Whether a session needs the user before it goes on (`requiresUserInteraction` in
/// `src/shared/activity-engine/activity-state.ts`).
pub type RequiresUserInteraction = fn(Option<ActivityState>) -> bool;

/// The session that stands for a task (`findSessionForTask` in
/// `src/renderer/stores/session-store/session-index.ts`).
pub type FindSessionForTask = for<'a> fn(&'a [Session], &str) -> Option<&'a Session>;

/// What a session's state means for the user (`src/shared/sessions/session-resume-eligibility.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SessionLifecyclePhase {
    Active,
    Paused,
    Ended,
}

/// Where a card stands in a column with an agent limit (`src/shared/sessions/column-run-order.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RunGroup {
    /// It holds one of the column's agent slots.
    Holding,
    InLine,
    Parked,
}

/// The session in one slot of a project's Command Terminal
/// (`src/renderer/stores/session-store/transient-session-slice.ts`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransientSessionEntry {
    pub project_id: String,
    pub slot: String,
    pub session_id: String,
    pub branch: Option<String>,
}
