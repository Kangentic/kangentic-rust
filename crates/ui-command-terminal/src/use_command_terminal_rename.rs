//! The name of a running terminal, and its change.

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::sessions::RenameTransient;
use kangentic_i18n::{language, t};
use kangentic_shared_domain::command_terminal::{
    command_terminal_display_name, normalize_command_terminal_name,
};
use kangentic_ui_hooks::ipc_error::ipc_failure_toast_fields_or;
use kangentic_ui_hooks::reactive::{Live, use_live, use_store};
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores_board::window::ToastVariant;

use crate::command_terminal_page::{error_text, use_command_terminal_page};

#[derive(Clone, PartialEq)]
pub struct CommandTerminalRename {
    /// The name somebody gave it, or the one its first prompt did.
    pub label: Option<String>,
    pub display_name: String,
    pub editing: bool,
    pub disabled_reason: Option<String>,
    pub start_editing: Callback<()>,
    /// The typed name, and whether Enter ended it.
    pub commit: Callback<(String, bool)>,
    pub cancel: Callback<()>,
}

/// A name on its way to the main process. The name itself can be none.
type PendingName = Option<Option<String>>;

pub fn use_command_terminal_rename(session_id: Option<&str>, slot: &str) -> CommandTerminalRename {
    let page = use_command_terminal_page();
    let session_id = session_id.filter(|id| !id.is_empty()).map(str::to_owned);
    let stored = use_store(page.sessions.store(), {
        let session_id = session_id.clone();
        move |state| {
            let id = session_id.as_ref()?;
            let session = state.sessions.iter().find(|session| session.id == *id)?;
            let is_named_by_user = session.command_terminal_named_by_user == Some(true);
            Some((session.command_terminal_label.clone().flatten(), is_named_by_user))
        }
    });
    let (stored_label, is_named_by_user) = stored.unwrap_or_default();
    let mut editing = use_signal(|| false);
    let pending = use_hook(Live::<PendingName>::default);
    // The stored name caught up. From now on it alone counts, also when it changes again.
    if pending.get().0.as_ref() == Some(&stored_label) {
        pending.set(|pending| pending.0 = None);
    }
    let label = use_live(&pending).unwrap_or(stored_label);

    let start_editing = use_callback({
        let is_started = session_id.is_some();
        move |()| {
            if is_started {
                editing.set(true);
            }
        }
    });
    let commit = use_callback({
        let (session_id, slot, label) = (session_id.clone(), slot.to_owned(), label.clone());
        move |(value, by_key): (String, bool)| {
            editing.set(false);
            let Some(session_id) = session_id.clone() else {
                return;
            };
            let name = normalize_command_terminal_name(Some(&value), Some(&slot), language());
            if name == label && (!by_key || is_named_by_user) {
                return;
            }
            pending.set(|pending| pending.0 = Some(name.clone()));
            let renamed = page.ask(RenameTransient { session_id, name });
            let (pending, toasts) = (pending.clone(), page.toasts.clone());
            drop(page.start(async move {
                let outcome = renamed.await;
                if !matches!(outcome, Ok(true)) {
                    pending.set(|pending| pending.0 = None);
                }
                if let Err(error) = outcome {
                    let fields = ipc_failure_toast_fields_or(&error, Some(&error_text(&error)), None);
                    toasts.add_toast(NewToast {
                        reported: fields.reported,
                        ..NewToast::timed(
                            ToastVariant::Error,
                            t!("Couldn't rename terminal"),
                            fields.message,
                        )
                    });
                }
            }));
        }
    });
    CommandTerminalRename {
        display_name: command_terminal_display_name(label.as_deref(), Some(slot), language()),
        label,
        editing: editing(),
        disabled_reason: session_id
            .is_none()
            .then(|| t!("Available once the terminal starts")),
        start_editing,
        commit,
        cancel: use_callback(move |()| editing.set(false)),
    }
}
