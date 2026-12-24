//! What the root of the main window works with: every store, the windows inside the page, and what later crates do
//! for it.
//!
//! Whoever starts the app makes one [`MainWindow`] and keeps it in a `GlobalSignal`, so that a live update of the
//! code does not reset it.

use std::ops::Deref;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_artifact_viewer::bridge::messages::tasks::TakeConversationExpired;
use kangentic_shared_types::ConversationExpiredNotice;
use kangentic_ui_helpers_board::page::Spawn;
use kangentic_ui_hooks::conversation_expired_toast::ConversationExpiredWindow;
use kangentic_ui_hooks::window::{Answer, HooksWindow};
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_windows::app::WindowsApp;

use crate::app_window::AppStores;
use crate::hooks::use_project_switch_effect::ShownProject;

/// What the root asks of parts that are ported after it.
pub trait MainWindowOutside {
    /// `reopenCommandTerminalPanelAfterRestart`. Nobody waits for it.
    fn reopen_command_terminal_panel(&self, project_id: &str);
}

/// The parts of a [`MainWindow`].
pub struct MainWindowParts {
    pub stores: AppStores,
    pub windows: WindowsApp,
    pub outside: Rc<dyn MainWindowOutside>,
    pub shown_project: ShownProject,
}

/// The main window, for its root. A clone is the same one.
#[derive(Clone)]
pub struct MainWindow(Rc<MainWindowParts>);

impl PartialEq for MainWindow {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Deref for MainWindow {
    type Target = MainWindowParts;

    fn deref(&self) -> &MainWindowParts {
        &self.0
    }
}

impl MainWindow {
    #[must_use]
    pub fn new(parts: MainWindowParts) -> Self {
        Self(Rc::new(parts))
    }

    /// The window the notices of an ended conversation show in.
    pub(crate) fn notices(&self) -> Rc<dyn ConversationExpiredWindow> {
        Rc::new(self.stores.clone())
    }
}

impl Spawn for AppStores {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.window.parts.spawn.spawn(work);
    }
}

impl HooksWindow for AppStores {
    fn current_project_id(&self) -> Option<String> {
        self.project_id()
    }

    fn add_toast(&self, toast: NewToast) {
        self.toasts.add_toast(toast);
    }

    fn open_task(&self, project_id: &str, task_id: &str) {
        Self::open_task(self, project_id, task_id);
    }
}

impl ConversationExpiredWindow for AppStores {
    fn take_conversation_expired(&self, project_id: &str) -> Answer<Vec<ConversationExpiredNotice>> {
        self.window.ask(TakeConversationExpired {
            project_id: project_id.to_owned(),
        })
    }
}
