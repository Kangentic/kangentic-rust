//! Asks before a task is deleted.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::dialogs::confirm_dialog::{ConfirmDialog, ConfirmVariant};

use crate::rich_text::without_tags;

#[component]
pub fn DeleteTaskDialog(
    #[props(into)] title: String,
    /// Hears whether "Don't ask again" was ticked.
    onconfirm: EventHandler<bool>,
    oncancel: EventHandler<()>,
) -> Element {
    let question = t!(
        "This will permanently delete \"{taskTitle}\" and its session data.",
        taskTitle = title.as_str()
    );
    rsx! {
        ConfirmDialog {
            title: t!("Delete task"),
            message: rsx! {
                p { {without_tags(&question)} }
                p { class: "text-red-400 font-medium", {t!("This action cannot be undone.")} }
            },
            confirm_label: t!("Delete"),
            variant: ConfirmVariant::Danger,
            show_dont_ask_again: true,
            test_id: "delete-task-dialog",
            onconfirm,
            oncancel,
        }
    }
}
