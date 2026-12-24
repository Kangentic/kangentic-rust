//! What this crate needs from parts of the app that are not ported yet. `open` in `Cargo.toml` lists them.
//!
//! The app's stores use this crate, so it never uses them. Each of their answers comes in as a value, a
//! closure or a trait, here or beside the function that takes it.

use serde::Serialize;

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
