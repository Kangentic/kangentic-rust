//! Asks before a task with a session or a worktree goes to the backlog.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::dialogs::confirm_dialog::ConfirmDialog;

use crate::rich_text::without_tags;

#[component]
pub fn SendToBacklogDialog(
    #[props(into)] title: String,
    /// Hears whether "Don't ask again" was ticked.
    onconfirm: EventHandler<bool>,
    oncancel: EventHandler<()>,
) -> Element {
    let question = t!(
        "This will move \"{taskTitle}\" to the backlog and clean up its session and worktree.",
        taskTitle = title.as_str()
    );
    rsx! {
        ConfirmDialog {
            title: t!("Send to Backlog"),
            message: rsx! {
                p { {without_tags(&question)} }
                p { class: "text-fg-muted mt-1", {t!("You can move it back to the board later.")} }
            },
            confirm_label: t!("Send to Backlog"),
            show_dont_ask_again: true,
            test_id: "send-to-backlog-dialog",
            onconfirm,
            oncancel,
        }
    }
}
