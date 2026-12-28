//! What the toasts of the root have in common.

use kangentic_shared_types::Number;
use kangentic_ui_hooks::account_toasts::ToastText;
use kangentic_ui_hooks::ipc_error::as_sentence;
use kangentic_ui_stores::toasts::{Callback, NewToast, ToastStay};
use kangentic_ui_stores::window::ToastVariant;

/// How long a toast with a reason in it stays.
pub(super) const REASON_MS: i32 = 12_000;

/// The toast, whose card opens something.
pub(super) fn opening(toast: NewToast, on_open: Option<Callback>) -> NewToast {
    NewToast { on_open, ..toast }
}

/// The toast, for a time of its own.
pub(super) fn lasting(toast: NewToast, duration_ms: i32) -> NewToast {
    NewToast {
        stay: ToastStay::Timed {
            duration_ms: Some(Number::from(duration_ms)),
        },
        ..toast
    }
}

/// A toast with these two lines.
pub(super) fn saying(variant: ToastVariant, text: ToastText) -> NewToast {
    NewToast::timed(variant, text.title, text.message)
}

/// The sentence, and after it the reason of the main process, which stays as it was written.
pub(super) fn with_reason(sentence: String, reason: Option<&str>) -> String {
    match reason.filter(|reason| !reason.is_empty()) {
        Some(reason) => format!("{sentence} {}", as_sentence(reason)),
        None => sentence,
    }
}
