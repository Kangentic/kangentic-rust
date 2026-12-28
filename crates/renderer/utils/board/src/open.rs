//! What this crate needs from parts of the app that are not ported yet. `open` in `Cargo.toml` lists them.
//!
//! The app's stores use this crate, so it never uses them. Each of their answers comes in as a value, a
//! closure or a trait, here or beside the function that takes it.

use std::fmt;
use std::rc::Rc;

use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::Session;
use serde::{Deserialize, Serialize};

/// The color and icon of a toast.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ToastVariant {
    Info,
    Warning,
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

/// The icon on a toast's button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ToastActionIcon {
    Review,
    Settings,
    Retry,
    Update,
}

/// A toast's button.
#[derive(Clone)]
pub struct ToastAction {
    pub label: String,
    pub icon: Option<ToastActionIcon>,
    pub on_click: Rc<dyn Fn()>,
}

impl fmt::Debug for ToastAction {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut fields = formatter.debug_struct("ToastAction");
        fields.field("label", &self.label).field("icon", &self.icon);
        fields.finish_non_exhaustive()
    }
}

/// A toast that stays until the user closes it (`PersistentToastInput` in
/// `src/renderer/stores/toast-store.ts`).
#[derive(Clone)]
pub struct PersistentToastInput {
    pub title: String,
    pub message: String,
    pub variant: ToastVariant,
    pub action: Option<ToastAction>,
    /// Runs when the user closes it, and not when the app takes it down.
    pub on_dismiss: Option<Rc<dyn Fn()>>,
}

impl fmt::Debug for PersistentToastInput {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut fields = formatter.debug_struct("PersistentToastInput");
        fields
            .field("title", &self.title)
            .field("action", &self.action);
        fields.finish_non_exhaustive()
    }
}

/// The window's toasts (`useToastStore` in `src/renderer/stores/toast-store.ts`).
pub trait Toasts {
    fn add_toast(&self, toast: TimedToastInput);
    /// Gives the toast's id.
    fn add_persistent_toast(&self, toast: PersistentToastInput) -> String;
    fn dismiss_toast(&self, id: &str);
    fn is_toast_shown(&self, id: &str) -> bool;
}

/// What a toast says of a call to main that failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailureFields {
    pub message: String,
    pub reported: bool,
}

impl FailureFields {
    #[must_use]
    pub fn into_toast(self, title: String) -> TimedToastInput {
        TimedToastInput {
            title,
            message: Some(self.message),
            variant: ToastVariant::Error,
            reported: Some(self.reported),
        }
    }
}

/// Reads an error for a toast (`ipcFailureToastFields` in `src/renderer/lib/ipc-error.ts`).
pub type IpcFailureToastFields = fn(&CaughtError) -> FailureFields;

/// The session that stands for a task (`findSessionForTask` in
/// `src/renderer/stores/session-store/session-index.ts`).
pub type FindSessionForTask = for<'a> fn(&'a [Session], &str) -> Option<&'a Session>;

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
