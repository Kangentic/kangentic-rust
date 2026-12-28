//! What this crate needs from parts of the app that are not ported yet. `open` in `Cargo.toml` lists them.
//!
//! The app's stores use this crate, so it never uses them. Each of their answers comes in as a value, a
//! closure or a trait, here or beside the function that takes it.

use std::rc::Rc;

use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{ActivityReason, ActivityState};
use kangentic_ui_utils_board::open::{TimedToastInput, Toasts};

/// The window's toasts, for one whose card opens what it is about (`onOpen` in
/// `src/renderer/stores/toast-store.ts`).
pub trait OpeningToasts: Toasts {
    fn add_opening_toast(&self, toast: OpeningToast);
}

/// A toast whose card opens what it is about.
#[derive(Clone)]
pub struct OpeningToast {
    pub toast: TimedToastInput,
    /// Whether it stays until the user closes it.
    pub is_persistent: bool,
    pub on_open: Rc<dyn Fn()>,
}

/// Reads an error of a call to main (`src/renderer/lib/ipc-error.ts`).
#[derive(Debug, Clone, Copy)]
pub struct IpcErrorTexts {
    /// `describeIpcError`: its text, or the second value when it has none. With none given that is
    /// "Unknown error".
    pub describe: fn(&CaughtError, Option<&str>) -> String,
    /// `asSentence`
    pub as_sentence: fn(&str) -> String,
    /// `ipcErrorWasReported`
    pub was_reported: fn(&CaughtError) -> bool,
}

/// What an agent that waits for the user needs (`AgentWaitKind` in
/// `src/renderer/components/board/agent-wait.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentWaitKind {
    Question,
    Approval,
    /// The agent did not say.
    Unknown,
}

/// `agentWaitKind` in the same file. `None` for an agent that works or has finished.
pub type AgentWaitKindOf =
    fn(Option<ActivityState>, Option<&ActivityReason>) -> Option<AgentWaitKind>;
