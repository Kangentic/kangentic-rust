//! The toast of a request that failed.

use std::rc::Rc;

use kangentic_artifact_viewer::bridge::messages::shell::ShowItemInFolder;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_backlog::asking::{ask, go_on};
use kangentic_ui_helpers_board::open::{self, PersistentToastInput, TimedToastInput};
use kangentic_ui_helpers_text::open::{OpeningToast, OpeningToasts};
use kangentic_ui_hooks::ipc_error::ipc_failure_toast_fields;
use kangentic_ui_kit::Core;
use kangentic_ui_stores::toasts::{Callback, NewToast, ToastAction, ToastStay, Toasts};
use kangentic_ui_stores::window::ToastVariant;

/// `{ title, ...ipcFailureToastFields(error), variant: 'error' }`
pub(crate) fn failure_toast(title: String, error: &CaughtError) -> NewToast {
    let fields = ipc_failure_toast_fields(error);
    NewToast {
        reported: fields.reported,
        ..NewToast::timed(ToastVariant::Error, title, fields.message)
    }
}

/// The window's toasts, for a helper that takes them behind its trait.
pub(crate) struct OpeningTabToasts(pub Toasts);

fn timed(toast: TimedToastInput) -> NewToast {
    let variant = match toast.variant {
        open::ToastVariant::Info => ToastVariant::Info,
        open::ToastVariant::Warning => ToastVariant::Warning,
        open::ToastVariant::Error => ToastVariant::Error,
    };
    NewToast {
        reported: toast.reported.unwrap_or(false),
        ..NewToast::timed(variant, toast.title, toast.message.unwrap_or_default())
    }
}

impl open::Toasts for OpeningTabToasts {
    fn add_toast(&self, toast: TimedToastInput) {
        self.0.add_toast(timed(toast));
    }

    fn add_persistent_toast(&self, toast: PersistentToastInput) -> String {
        let callback = |run: Rc<dyn Fn()>| Callback::new(move || run());
        let action = toast.action.map(|action| ToastAction {
            label: action.label,
            icon: action.icon,
            on_click: callback(action.on_click),
        });
        self.0.add_toast(NewToast {
            stay: ToastStay::Persistent {
                action,
                on_dismiss: toast.on_dismiss.map(callback),
            },
            ..timed(TimedToastInput {
                variant: toast.variant,
                title: toast.title,
                message: Some(toast.message),
                reported: None,
            })
        })
    }

    fn dismiss_toast(&self, id: &str) {
        self.0.set(|state| state.dismiss_toast(id));
    }

    fn is_toast_shown(&self, id: &str) -> bool {
        self.0.get().is_shown(id)
    }
}

impl OpeningToasts for OpeningTabToasts {
    fn add_opening_toast(&self, toast: OpeningToast) {
        let on_open = toast.on_open;
        let mut shown = timed(toast.toast);
        shown.on_open = Some(Callback::new(move || on_open()));
        if toast.is_persistent {
            shown.stay = ToastStay::Persistent {
                action: None,
                on_dismiss: None,
            };
        }
        self.0.add_toast(shown);
    }
}

/// `shell.showItemInFolder`, for a click on a toast.
pub(crate) fn show_in_folder(core: &Core) -> Rc<dyn Fn(&str)> {
    let core = core.clone();
    Rc::new(move |path| {
        let (core, full_path) = (core.clone(), path.to_owned());
        drop(go_on(
            async move { ask(&core, ShowItemInFolder { full_path }).await },
        ));
    })
}
