//! What this crate needs from parts of the app that are not ported yet. `open` in `Cargo.toml` lists them.
//!
//! The app's stores use this crate, so it never uses them. Each of their answers comes in as a value, a
//! closure or a trait, here or beside the function that takes it.

use std::rc::Rc;

use kangentic_shared_content::error_reporting::handled_error_copy::{CaughtError, HandledErrorContexts};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The modifier keys that were down at a click (`ClickModifiers` in `src/renderer/utils/keybindings.ts`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(clippy::struct_excessive_bools, reason = "the four keys of the page's event")]
pub struct ClickModifiers {
    pub ctrl_key: bool,
    pub meta_key: bool,
    pub alt_key: bool,
    pub shift_key: bool,
}

/// The key chips of a shortcut (`formatComboSegments` in `src/renderer/utils/keybindings.ts`).
pub type FormatComboSegments = Box<dyn Fn(&str) -> Vec<String>>;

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
    /// Whether the error the toast tells of was sent to error reporting. `None` leaves it out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reported: Option<bool>,
    pub variant: ToastVariant,
}

/// The window's toasts (`useToastStore` in `src/renderer/stores/toast-store.ts`).
pub trait Toasts {
    fn add_toast(&self, toast: TimedToastInput);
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
            reported: Some(self.reported),
            variant: ToastVariant::Error,
        }
    }
}

/// The log of what terminals did, which only a development build keeps (`traceTerminalRenderer` in
/// `src/renderer/utils/terminal-grid-registry.ts`).
pub trait RendererTrace {
    /// `detail` is null when there is nothing to add.
    fn trace_terminal_renderer(&self, session_id: Option<&str>, event: &str, detail: Value);
}

/// Reports a failure the app carried on from, by its area, its operation, the error and fixed facts
/// (`reportRendererFailure` in `src/renderer/utils/renderer-failure.ts`).
pub type ReportRendererFailure = Rc<dyn Fn(&'static str, &'static str, &CaughtError, HandledErrorContexts)>;

/// Reads an error for a toast (`ipcFailureToastFields` in `src/renderer/lib/ipc-error.ts`).
pub type IpcFailureToastFields = fn(&CaughtError) -> FailureFields;
