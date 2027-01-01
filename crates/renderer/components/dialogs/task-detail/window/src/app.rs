//! What a task's window needs of the rest of the app. Whoever starts a window of the system gives one
//! [`TaskDetailApp`] to its components: the board's window, and the window a task has to itself.

use std::ops::Deref;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_core_link::Request;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::GitActionStep;
use kangentic_ui_common::page::{self, Frame};
use kangentic_ui_hooks::knowledge_graph_support::Computer;
use kangentic_ui_hooks::projects::use_cross_project_page::AppPages;
use kangentic_ui_hooks::reactive::Live;
use kangentic_ui_hooks::window::HooksWindow;
use kangentic_ui_kit::link::Core;
use kangentic_ui_stores::backlog::Backlog;
use kangentic_ui_stores::config::Configs;
use kangentic_ui_stores::projects::ProjectsState;
use kangentic_ui_stores::sessions::SessionReplica;
use kangentic_ui_stores::{Board, Running, Store, Subscription, start};
use kangentic_ui_stores_board::Sessions;
use kangentic_ui_stores_board::screen::ask;
use kangentic_ui_utils_board::terminal::terminal_capture_registry::TerminalCaptures;
use kangentic_ui_utils_text::page::Timers;
use kangentic_ui_utils_text::terminal::terminal_find_registry::TerminalFindRegistry;
use wasm_bindgen_futures::JsFuture;

use crate::elsewhere::Elsewhere;

/// The parts of a [`TaskDetailApp`].
pub struct TaskDetailParts {
    pub core: Core,
    pub window: Rc<dyn HooksWindow>,
    pub board: Board,
    pub backlog: Backlog,
    /// The panels of a task's window.
    pub sessions: Sessions,
    /// The sessions themselves. It has the same store as [`Self::sessions`].
    pub replica: SessionReplica,
    pub configs: Configs,
    pub projects: Store<ProjectsState>,
    pub pages: AppPages,
    /// The terminals this window shows, for whoever copies what one of them has on screen.
    pub captures: Rc<TerminalCaptures>,
    /// The find bars of those terminals.
    pub finds: TerminalFindRegistry,
    pub timers: Rc<dyn Timers>,
    /// The computer the app runs on.
    pub computer: Computer,
    pub page: Rc<dyn TaskDetailPage>,
    pub elsewhere: Rc<dyn Elsewhere>,
}

/// The app, as a task's window sees it. A clone is the same one.
#[derive(Clone)]
pub struct TaskDetailApp(Rc<Inner>);

struct Inner {
    parts: TaskDetailParts,
    /// The git action that runs in each checkout, by its folder. Every place that shows the checkout reads it.
    git_busy: Live<IndexMap<String, GitActionStep>>,
}

impl PartialEq for TaskDetailApp {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Deref for TaskDetailApp {
    type Target = TaskDetailParts;

    fn deref(&self) -> &TaskDetailParts {
        &self.0.parts
    }
}

/// Gives the app to every component below.
pub fn use_task_detail_app_provider(app: impl FnOnce() -> TaskDetailApp) -> TaskDetailApp {
    use_context_provider(app)
}

#[must_use]
pub fn use_task_detail_app() -> TaskDetailApp {
    use_context::<TaskDetailApp>()
}

impl TaskDetailApp {
    #[must_use]
    pub fn new(parts: TaskDetailParts) -> Self {
        Self(Rc::new(Inner {
            parts,
            git_busy: Live::default(),
        }))
    }

    pub(crate) fn git_busy(&self) -> &Live<IndexMap<String, GitActionStep>> {
        &self.0.git_busy
    }

    /// Runs work up to its first wait at once, and the rest whether or not anybody waits for it. It goes on when
    /// the component that started it is gone.
    pub fn start<T: 'static>(&self, work: impl Future<Output = T> + 'static) -> Running<T> {
        start(|rest| self.window.spawn(rest), work)
    }

    /// Asks the core at once. Drop what comes back when no answer is needed.
    pub fn ask<Message: Request>(
        &self,
        message: Message,
    ) -> Running<Result<Message::Answer, CaughtError>> {
        ask(&self.core, |rest| self.window.spawn(rest), message)
    }

    /// Runs `run` once after `delay_ms`, unless what comes back is dropped before.
    #[must_use = "dropping it calls the timer off"]
    pub fn after(&self, delay_ms: u32, run: impl FnOnce() + 'static) -> Subscription {
        let timer = self.timers.set_timeout(f64::from(delay_ms), Box::new(run));
        let timers = Rc::clone(&self.timers);
        Subscription::new(move || timers.clear_timeout(timer))
    }
}

/// What a task's window does to the page around it. Each function is one call.
pub trait TaskDetailPage {
    /// `navigator.clipboard.writeText`, whose answer nobody reads.
    fn write_clipboard(&self, text: &str);
    /// The same, and says whether it worked. It has started when this returns.
    fn copy_text(&self, text: &str) -> LocalBoxFuture<'static, Result<(), CaughtError>>;
    /// Sends `terminal-panel-resize` to the page: every terminal takes the size of its pane.
    fn refit_terminals(&self);
    /// Runs `run` just before the next frame, unless what comes back is dropped before.
    fn next_frame(&self, run: Box<dyn FnOnce()>) -> Subscription;
}

/// The browser's own page.
pub struct BrowserPage;

impl TaskDetailPage for BrowserPage {
    fn write_clipboard(&self, text: &str) {
        if let Some(window) = page::window() {
            // The original waits for no answer either.
            let _ = window.navigator().clipboard().write_text(text);
        }
    }

    fn copy_text(&self, text: &str) -> LocalBoxFuture<'static, Result<(), CaughtError>> {
        let copying = page::window().map(|window| window.navigator().clipboard().write_text(text));
        async move {
            let Some(copying) = copying else {
                return Err(CaughtError::default());
            };
            let copied = JsFuture::from(copying).await;
            copied.map(|_| ()).map_err(|error| CaughtError {
                message: format!("{error:?}"),
                ..CaughtError::default()
            })
        }
        .boxed_local()
    }

    fn refit_terminals(&self) {
        let Some(window) = page::window() else {
            return;
        };
        if let Ok(event) = web_sys::Event::new("terminal-panel-resize") {
            // Fails only for an event that is being sent already.
            let _ = window.dispatch_event(&event);
        }
    }

    fn next_frame(&self, run: Box<dyn FnOnce()>) -> Subscription {
        let frame = Frame::new(run);
        Subscription::new(move || drop(frame))
    }
}
