//! What the window asks, over itself.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::ConfigPatch;
use kangentic_ui_board::task_menus::send_to_backlog_dialog::SendToBacklogDialog;
use kangentic_ui_common::dialogs::confirm_dialog::{ConfirmDialog, ConfirmVariant};
use kangentic_ui_common::overlays::image_preview_overlay::ImagePreviewOverlay;
use kangentic_ui_stores::config::Configs;
use kangentic_ui_task_detail::AttachmentsState;
use kangentic_ui_task_detail::use_task_actions::TaskActions;
use serde_json::{Map, Value};

use crate::components::unsaved_edits::{Leaving, UnsavedEditsQuestion};

/// The answers to the question about unsaved edits.
#[derive(Clone, Copy)]
pub(super) struct UnsavedAnswers {
    pub(super) save: Callback<()>,
    pub(super) discard: Callback<()>,
    pub(super) keep_editing: Callback<()>,
}

/// They come beside the window and never in place of it, so its body stays.
pub(super) fn questions(
    title: &str,
    actions: &TaskActions,
    configs: &Configs,
    unsaved: (Option<Leaving>, bool, UnsavedAnswers),
    attachments: &AttachmentsState,
) -> Element {
    let act = |run: fn(&TaskActions)| {
        let actions = actions.clone();
        move |()| run(&actions)
    };
    let send_to_backlog = {
        let (actions, configs) = (actions.clone(), configs.clone());
        move |dont_ask_again: bool| {
            if dont_ask_again {
                let patch = Map::from_iter([("skipDeleteConfirm".to_owned(), Value::Bool(true))]);
                drop(configs.update_config(ConfigPatch(patch)));
            }
            drop(actions.send_to_backlog_now());
        }
    };
    let delete = {
        let actions = actions.clone();
        move |dont_ask_again: bool| drop(actions.delete(dont_ask_again))
    };
    let enable_worktree = act(|actions| drop(actions.enable_worktree()));
    let (leaving, can_save, answers) = unsaved;
    let close_preview = {
        let attachments = attachments.clone();
        move |()| attachments.close_preview()
    };
    rsx! {
        if actions.asks_to_send_to_backlog() {
            SendToBacklogDialog {
                title,
                onconfirm: send_to_backlog,
                oncancel: act(|actions| actions.set_asks_to_send_to_backlog(false)),
            }
        }
        if actions.asks_to_delete() {
            ConfirmDialog {
                title: t!("Delete task"),
                message: rsx! {
                    p { {t!("This will permanently delete the task, its session history, and any associated worktree.")} }
                    p { class: "text-red-400 font-medium", {t!("This action cannot be undone.")} }
                },
                confirm_label: t!("Delete"),
                variant: ConfirmVariant::Danger,
                show_dont_ask_again: true,
                onconfirm: delete,
                oncancel: act(|actions| actions.set_asks_to_delete(false)),
            }
        }
        if let Some(leaving) = leaving {
            UnsavedEditsQuestion {
                leaving,
                can_save,
                onsave: answers.save,
                ondiscard: answers.discard,
                oncancel: answers.keep_editing,
            }
        }
        if actions.asks_to_enable_worktree() {
            ConfirmDialog {
                title: t!("Enable worktree?"),
                message: t!("This will create an isolated worktree for this task. Your session history will be preserved and the agent will continue from where it left off in the new worktree."),
                confirm_label: t!("Enable"),
                variant: ConfirmVariant::Default,
                onconfirm: move |_| enable_worktree(()),
                oncancel: act(TaskActions::keep_without_worktree),
            }
        }
        if let Some(preview) = attachments.preview() {
            ImagePreviewOverlay {
                url: preview.url,
                filename: preview.filename,
                onclose: close_preview,
            }
        }
    }
}
