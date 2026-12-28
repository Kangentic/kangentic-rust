//! Copies the number of a task: `useCopyDisplayId.ts`.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::Number;
use kangentic_ui_hooks::reactive::{Live, use_live};
use kangentic_ui_stores::Subscription;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;

use crate::app::use_task_detail_app;

/// How long the button shows that it copied.
const COPIED_MS: u32 = 1500;

#[derive(Clone, Copy, PartialEq)]
pub struct CopyDisplayId {
    /// Whether it was copied just now.
    pub copied: bool,
    pub copy: Callback<()>,
}

#[must_use]
pub fn use_copy_display_id(display_id: Number) -> CopyDisplayId {
    let app = use_task_detail_app();
    let copied = use_hook(Live::<bool>::default);
    let timer = use_hook(|| Rc::new(RefCell::new(None::<Subscription>)));
    let shows = use_live(&copied);
    let copy = use_callback(move |()| {
        // Agents read it, so it is English in every language.
        app.page.write_clipboard(&format!("Task #{display_id}"));
        app.window.add_toast(NewToast::timed(
            ToastVariant::Info,
            t!("Task ID copied"),
            format!("#{display_id}"),
        ));
        copied.set(|copied| copied.0 = true);
        let copied = copied.clone();
        let rings = app.after(COPIED_MS, move || {
            copied.set(|copied| copied.0 = false);
        });
        // Calls off the one before.
        timer.replace(Some(rings));
    });
    CopyDisplayId {
        copied: shows,
        copy,
    }
}
