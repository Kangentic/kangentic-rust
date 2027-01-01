//! The window's toasts for the helpers of other crates that take them as a trait.

use std::rc::Rc;

use kangentic_ui_stores::toasts::{Callback, NewToast, ToastAction, ToastStay, Toasts};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_utils_board::open::{
    PersistentToastInput, TimedToastInput, ToastVariant as HelperVariant, Toasts as HelperToasts,
};
use kangentic_ui_utils_text::open::{OpeningToast, OpeningToasts};

pub(crate) struct WindowToasts(pub Toasts);

const fn variant_of(variant: HelperVariant) -> ToastVariant {
    match variant {
        HelperVariant::Info => ToastVariant::Info,
        HelperVariant::Warning => ToastVariant::Warning,
        HelperVariant::Error => ToastVariant::Error,
    }
}

fn callback(run: Rc<dyn Fn()>) -> Callback {
    Callback::new(move || run())
}

fn timed(toast: TimedToastInput) -> NewToast {
    NewToast {
        reported: toast.reported.unwrap_or_default(),
        ..NewToast::timed(
            variant_of(toast.variant),
            toast.title,
            toast.message.unwrap_or_default(),
        )
    }
}

impl HelperToasts for WindowToasts {
    fn add_toast(&self, toast: TimedToastInput) {
        self.0.add_toast(timed(toast));
    }

    fn add_persistent_toast(&self, toast: PersistentToastInput) -> String {
        let action = toast.action.map(|action| ToastAction {
            label: action.label,
            icon: action.icon,
            tip: None,
            on_click: callback(action.on_click),
        });
        self.0.add_toast(NewToast {
            stay: ToastStay::Persistent {
                action,
                on_dismiss: toast.on_dismiss.map(callback),
            },
            ..NewToast::timed(variant_of(toast.variant), toast.title, toast.message)
        })
    }

    fn dismiss_toast(&self, id: &str) {
        self.0.set(|state| state.dismiss_toast(id));
    }

    fn is_toast_shown(&self, id: &str) -> bool {
        self.0.get().is_shown(id)
    }
}

impl OpeningToasts for WindowToasts {
    fn add_opening_toast(&self, toast: OpeningToast) {
        let mut shown = timed(toast.toast);
        shown.on_open = Some(callback(toast.on_open));
        if toast.is_persistent {
            shown.stay = ToastStay::Persistent {
                action: None,
                on_dismiss: None,
            };
        }
        self.0.add_toast(shown);
    }
}
