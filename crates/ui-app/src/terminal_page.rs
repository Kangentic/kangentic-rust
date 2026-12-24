//! What the terminals of one window share.

use std::ops::Deref;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use kangentic_artifact_viewer::bridge::messages::sessions::CopyFileToHost;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_helpers_board::open::{self as helpers, PersistentToastInput, TimedToastInput, Toasts};
use kangentic_ui_helpers_text::page::Timers;
use kangentic_ui_helpers_text::terminal_file_place::{HostFiles, TerminalFilePlace};
use kangentic_ui_helpers_text::terminal_layout_transition::TerminalLayouts;
use kangentic_ui_stores::toasts::{self, NewToast};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_windows::terminal::browser::PageElement;
use kangentic_ui_windows::terminal::manager_resize_gate::ManagerResizeGate;

use crate::frame::Frame;

/// The parts of a [`TerminalPage`]. The window makes each of them once.
pub struct TerminalPageParts {
    /// This computer: `win32`, `darwin` or `linux`.
    pub platform: String,
    pub timers: Rc<dyn Timers>,
    pub layouts: Rc<TerminalLayouts<PageElement>>,
    pub resize_gate: ManagerResizeGate,
    /// Where a dropped file is on this computer: `webUtils.getPathForFile`. Only who opened the window knows it.
    pub path_for_file: Box<dyn Fn(&web_sys::File) -> String>,
}

/// The window, as its terminals see it. A clone is the same one.
#[derive(Clone)]
pub struct TerminalPage(Rc<TerminalPageParts>);

impl TerminalPage {
    #[must_use]
    pub fn new(parts: TerminalPageParts) -> Self {
        Self(Rc::new(parts))
    }
}

impl Deref for TerminalPage {
    type Target = TerminalPageParts;

    fn deref(&self) -> &TerminalPageParts {
        &self.0
    }
}

/// Gives the window to every terminal below.
pub fn use_terminal_page_provider(page: impl FnOnce() -> TerminalPage) -> TerminalPage {
    use_context_provider(page)
}

#[must_use]
pub fn use_terminal_page() -> TerminalPage {
    use_context::<TerminalPage>()
}

const fn variant(variant: helpers::ToastVariant) -> ToastVariant {
    match variant {
        helpers::ToastVariant::Info => ToastVariant::Info,
        helpers::ToastVariant::Warning => ToastVariant::Warning,
        helpers::ToastVariant::Error => ToastVariant::Error,
    }
}

impl Toasts for Frame {
    fn add_toast(&self, toast: TimedToastInput) {
        let message = toast.message.unwrap_or_default();
        self.host.add_toast(NewToast {
            reported: toast.reported == Some(true),
            ..NewToast::timed(variant(toast.variant), toast.title, message)
        });
    }

    fn add_persistent_toast(&self, toast: PersistentToastInput) -> String {
        let action = toast.action.map(|action| toasts::ToastAction {
            label: action.label,
            icon: action.icon,
            on_click: toasts::Callback::new(move || (action.on_click)()),
        });
        let mut shown = NewToast::persistent(variant(toast.variant), toast.title, toast.message, action);
        if let toasts::ToastStay::Persistent { on_dismiss, .. } = &mut shown.stay {
            *on_dismiss = toast.on_dismiss.map(|run| toasts::Callback::new(move || run()));
        }
        self.host.add_toast(shown)
    }

    fn dismiss_toast(&self, id: &str) {
        self.toasts.set(|toasts| toasts.dismiss_toast(id));
    }

    fn is_toast_shown(&self, id: &str) -> bool {
        self.toasts.get().toasts.iter().any(|toast| toast.id == id)
    }
}

impl HostFiles for Frame {
    fn copy_file_to_host(
        &self,
        session_id: &str,
        file_path: &str,
    ) -> LocalBoxFuture<'static, Result<Option<TerminalFilePlace>, CaughtError>> {
        let copied = self.ask(CopyFileToHost {
            session_id: session_id.to_owned(),
            local_path: file_path.to_owned(),
        });
        Box::pin(async move {
            let on_host = copied.await?;
            Ok(on_host.map(|file| TerminalFilePlace {
                path: file.path,
                shell_name: Some(file.shell_name),
            }))
        })
    }
}
