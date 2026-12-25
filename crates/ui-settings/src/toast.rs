//! The toast of a request that failed.

use std::rc::Rc;

use kangentic_artifact_viewer::bridge::messages::shell::ShowItemInFolder;
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{ConfigSetResult, Number};
use kangentic_ui_backlog::asking::{ask, go_on};
use kangentic_ui_helpers_board::open::{self, PersistentToastInput, TimedToastInput};
use kangentic_ui_helpers_text::open::{OpeningToast, OpeningToasts};
use kangentic_ui_hooks::ipc_error::{ipc_failure_toast_fields, ipc_failure_toast_fields_or};
use kangentic_ui_kit::Core;
use kangentic_ui_stats_accounts::app::StatsAccountsApp;
use kangentic_ui_stores::Running;
use kangentic_ui_stores::toasts::{Callback, NewToast, ToastAction, ToastStay, Toasts};
use kangentic_ui_stores::window::ToastVariant;

const NOT_SAVED_TOAST_MS: f64 = 12_000.0;

/// `{ title, ...ipcFailureToastFields(error), variant: 'error' }`
pub(crate) fn failure_toast(title: String, error: &CaughtError) -> NewToast {
    let fields = ipc_failure_toast_fields(error);
    NewToast {
        reported: fields.reported,
        ..NewToast::timed(ToastVariant::Error, title, fields.message)
    }
}

/// The toast of `reportSettingWrite` in `AppSettingsPanel.tsx`.
fn not_saved(message: String, reported: bool) -> NewToast {
    NewToast {
        reported,
        stay: ToastStay::Timed {
            duration_ms: Some(Number::from(NOT_SAVED_TOAST_MS)),
        },
        ..NewToast::timed(ToastVariant::Error, t!("Setting not saved"), message)
    }
}

/// Reports a save that failed, and gives the toast that says so.
pub(crate) fn failed_save(app: &StatsAccountsApp, error: &CaughtError) -> NewToast {
    app.window.report_failure("settings", "write", error);
    let fallback = t!("The change was not written.");
    let fields = ipc_failure_toast_fields_or(error, Some(&fallback), None);
    not_saved(fields.message, fields.reported)
}

/// Says when settings were not saved. For a change made after the panel that says so for its tabs has closed.
pub(crate) fn watch_save(app: &StatsAccountsApp, write: Running<Result<ConfigSetResult, CaughtError>>) {
    let watching = app.clone();
    app.window.spawn(Box::pin(async move {
        let toast = match write.await {
            Ok(result) if result.persisted => return,
            Ok(_) => not_saved(t!("Kangentic could not write its settings file."), false),
            Err(error) => failed_save(&watching, &error),
        };
        watching.toasts.add_toast(toast);
    }));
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
