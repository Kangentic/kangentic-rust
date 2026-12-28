//! What a task window asks before it goes with edits that nobody saved.
//!
//! In the original this is `confirmDiscard` of `TaskDetailWindow`, and the functions around it.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::dialogs::confirm_dialog::{
    ConfirmDialog, ConfirmVariant, SecondaryAction,
};

/// How the task leaves the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leaving {
    Close,
    /// Into a window of its own, which main answers by closing this one without asking.
    PopOut,
}

/// The question, while it is up. Each function that gives a way back says to go that way now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UnsavedEdits {
    asks: Option<Leaving>,
}

impl UnsavedEdits {
    /// What the question on screen is about.
    #[must_use]
    pub const fn asks(self) -> Option<Leaving> {
        self.asks
    }

    /// The user wants to leave. With unsaved edits the question comes up, and nothing else does while it is there.
    pub fn leave(&mut self, leaving: Leaving, has_unsaved_edits: bool) -> Option<Leaving> {
        if self.asks.is_some() {
            return None;
        }
        if has_unsaved_edits {
            self.asks = Some(leaving);
            return None;
        }
        Some(leaving)
    }

    pub fn keep_editing(&mut self) {
        self.asks = None;
    }

    pub fn discard(&mut self) -> Option<Leaving> {
        self.asks.take()
    }

    /// Save first, then go. While an earlier save still runs the question stays, because this one would be dropped,
    /// and the way out with it.
    pub fn save(&mut self, is_saving: bool) -> Option<Leaving> {
        if is_saving { None } else { self.asks.take() }
    }
}

/// The question on screen. A form that cannot be saved offers no Save.
#[component]
pub fn UnsavedEditsQuestion(
    leaving: Leaving,
    can_save: bool,
    onsave: EventHandler<()>,
    ondiscard: Callback<()>,
    oncancel: EventHandler<()>,
) -> Element {
    let test_id = "task-detail-unsaved-confirm";
    if can_save {
        let title = match leaving {
            Leaving::PopOut => t!("Save changes first?"),
            Leaving::Close => t!("Save changes before closing?"),
        };
        return rsx! {
            ConfirmDialog {
                title,
                confirm_label: t!("Save"),
                cancel_label: t!("Keep editing"),
                message: t!("Your edits to this task are not saved."),
                secondary_action: SecondaryAction {
                    label: t!("Discard"),
                    onclick: ondiscard,
                    test_id: Some("task-detail-unsaved-discard".to_owned()),
                },
                test_id,
                onconfirm: move |_| onsave.call(()),
                oncancel,
            }
        };
    }
    let message = match leaving {
        Leaving::PopOut => t!("A new window opens without your unsaved edits to this task."),
        Leaving::Close => t!("Closing now will discard your unsaved edits to this task."),
    };
    rsx! {
        ConfirmDialog {
            title: t!("Discard unsaved changes?"),
            variant: ConfirmVariant::Warning,
            confirm_label: t!("Discard"),
            cancel_label: t!("Keep editing"),
            message,
            test_id,
            onconfirm: move |_| ondiscard.call(()),
            oncancel,
        }
    }
}
