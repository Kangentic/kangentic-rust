//! The toasts of the crates below the stores, as the toast store takes them.

use kangentic_ui_stores::toasts::{Callback, NewToast, ToastAction, ToastStay};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_utils_board::open::{self as helpers, PersistentToastInput, TimedToastInput};

pub(crate) const fn variant(variant: helpers::ToastVariant) -> ToastVariant {
    match variant {
        helpers::ToastVariant::Info => ToastVariant::Info,
        helpers::ToastVariant::Warning => ToastVariant::Warning,
        helpers::ToastVariant::Error => ToastVariant::Error,
    }
}

pub(crate) fn timed_toast(toast: TimedToastInput) -> NewToast {
    let message = toast.message.unwrap_or_default();
    NewToast {
        reported: toast.reported == Some(true),
        ..NewToast::timed(variant(toast.variant), toast.title, message)
    }
}

pub(crate) fn persistent_toast(toast: PersistentToastInput) -> NewToast {
    let action = toast.action.map(|action| ToastAction {
        label: action.label,
        icon: action.icon,
        tip: None,
        on_click: Callback::new(move || (action.on_click)()),
    });
    let on_dismiss = toast.on_dismiss.map(|run| Callback::new(move || run()));
    NewToast {
        stay: ToastStay::Persistent { action, on_dismiss },
        ..NewToast::timed(variant(toast.variant), toast.title, toast.message)
    }
}
