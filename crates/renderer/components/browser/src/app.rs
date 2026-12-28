//! What a Browser pane needs of the rest of the app.
//!
//! Whoever starts the app makes one [`BrowserApp`] and gives it to the root of each window that shows panes.

use std::ops::Deref;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::Push;
use kangentic_core_link::Request;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_kit::link::Core;
use kangentic_ui_pop_out::app::Pushes;
use kangentic_ui_stores::agent_drive::AgentDriveState;
use kangentic_ui_stores::toasts::Toasts;
use kangentic_ui_stores_board::screen::ask;
use kangentic_ui_stores_board::window::Window;
use kangentic_ui_stores_board::{Running, Sessions, Store, Subscription};
use kangentic_ui_utils_board::browser_navigation_registry::BrowserNavigationTargets;
use kangentic_ui_utils_board::dictation_target::LastFocusedTerminal;
use kangentic_ui_utils_text::page::Timers;
use kangentic_ui_utils_text::window_closing::WindowClosing;
use serde_json::Value;

use crate::capture_composite::CompositeCanvas;
use crate::pane_keyboard::PaneKeyboard;
use crate::webview_types::Webviews;

/// Types into the terminal of a session.
pub type WriteToSession = Box<dyn Fn(&str, &str)>;

/// The parts of a [`BrowserApp`].
pub struct BrowserParts {
    pub core: Core,
    pub pushes: Rc<dyn Pushes>,
    pub timers: Rc<dyn Timers>,
    /// Runs work, and reports what failed.
    pub window: Rc<dyn Window>,
    pub sessions: Sessions,
    pub drives: Store<AgentDriveState>,
    pub toasts: Toasts,
    pub closing: Rc<WindowClosing>,
    /// Where the back and forward buttons of a mouse go.
    pub targets: BrowserNavigationTargets,
    /// Dictation, and the keyboard while an agent works.
    pub keyboard: Rc<dyn PaneKeyboard>,
    /// The terminal the user typed in last. It gets the keys the user types while an agent has the page.
    pub last_focused: Rc<LastFocusedTerminal>,
    /// Types into the terminal of a session: `window.electronAPI.sessions.write`.
    pub write_to_session: WriteToSession,
    pub webviews: Rc<dyn Webviews>,
    pub canvas: Rc<dyn CompositeCanvas>,
    /// `crypto.randomUUID()`
    pub create_id: Box<dyn Fn() -> String>,
    /// Whether the app runs on Windows: `window.electronAPI.platform`.
    pub is_windows: bool,
    /// `isPopOutWindow()`: the pane has a window of its own.
    pub is_pop_out: bool,
}

/// The app, as a pane sees it. A clone is the same one.
#[derive(Clone)]
pub struct BrowserApp(Rc<BrowserParts>);

impl PartialEq for BrowserApp {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Deref for BrowserApp {
    type Target = BrowserParts;

    fn deref(&self) -> &BrowserParts {
        &self.0
    }
}

/// Gives the app to every component below.
pub fn use_browser_app_provider(app: impl FnOnce() -> BrowserApp) -> BrowserApp {
    use_context_provider(app)
}

#[must_use]
pub fn use_browser_app() -> BrowserApp {
    use_context::<BrowserApp>()
}

impl BrowserApp {
    #[must_use]
    pub fn new(parts: BrowserParts) -> Self {
        Self(Rc::new(parts))
    }

    /// Asks the core at once. Drop what comes back when no answer is needed.
    pub fn ask<Message: Request>(
        &self,
        message: Message,
    ) -> Running<Result<Message::Answer, CaughtError>> {
        ask(&self.core, |rest| self.window.spawn(rest), message)
    }

    /// Runs `work` up to its first wait, and the rest also when the pane is gone.
    pub(crate) fn start<T: 'static>(&self, work: impl Future<Output = T> + 'static) -> Running<T> {
        kangentic_ui_stores_board::start(|rest| self.window.spawn(rest), work)
    }

    /// Hears what the main process tells this window, until what comes back is dropped.
    pub fn hear<Message: Push>(&self, listener: impl Fn(Message) + 'static) -> Subscription {
        let hear = move |push: Value| match serde_json::from_value(push) {
            Ok(push) => listener(push),
            Err(error) => {
                tracing::error!(method = Message::METHOD, %error, "a push could not be read")
            }
        };
        self.pushes.hear(Message::CHANNEL, Box::new(hear))
    }

    /// Runs `run` later, unless what comes back is dropped first.
    pub(crate) fn later(&self, delay_ms: f64, run: impl FnOnce() + 'static) -> Subscription {
        let timer = self.timers.set_timeout(delay_ms, Box::new(run));
        let timers = Rc::clone(&self.timers);
        Subscription::new(move || timers.clear_timeout(timer))
    }
}
