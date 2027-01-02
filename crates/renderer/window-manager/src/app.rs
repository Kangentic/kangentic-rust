//! What the windows need of the rest of the app.
//!
//! Whoever starts the app makes one [`WindowsApp`] and gives it to the root. A state is a store the windows read.
//! What they do to one goes through [`WindowsHost`], and [`AppHost`] is that over the app's own stores.

use std::ops::Deref;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_core_link::Request;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::pop_out::task_detail_pop_out_key;
use kangentic_shared_types::{SerializedWorkspace, Task};
use kangentic_ui_browser::close_browser::close_browser_for_task;
use kangentic_ui_kit::link::Core;
use kangentic_ui_pop_out::app::Pushes;
use kangentic_ui_stores::config::{ConfigState, Configs};
use kangentic_ui_stores::pop_out::PopOutState;
use kangentic_ui_stores::projects::{Projects, ProjectsState};
use kangentic_ui_stores::sessions::{DetailOptions, SessionReplica};
use kangentic_ui_stores::toasts::{NewToast, Toasts};
use kangentic_ui_stores_board::screen::ask;
use kangentic_ui_stores_board::sessions::BrowserOpenOptions;
use kangentic_ui_stores_board::window::Window;
use kangentic_ui_stores_board::{
    Board, BoardState, Running, SessionState, Sessions, Shared, Store, Subscription,
};
use kangentic_ui_utils_board::input::overlay_gate::OverlayGate;
use kangentic_ui_utils_text::page::Timers;
use kangentic_ui_utils_text::terminal::terminal_layout_transition::TerminalLayouts;
use kangentic_ui_utils_text::window_closing::WindowClosing;
use kangentic_window_api::messages::Push;
use serde_json::Value;

use crate::dnd::gesture_page::BrowserGestures;
use crate::store::window_store::WindowManagers;
use crate::terminal::browser::PageElement;
use crate::terminal::resize_coalescer::WindowTerminalResizes;
use crate::views::WindowViews;

/// What the windows do to the rest of the app. A function has the name of its action in the original.
pub trait WindowsHost {
    /// Milliseconds since 1970, UTC.
    fn now(&self) -> i64;
    /// Runs work that nobody waits for. It must go on when the screen that started it goes away.
    fn spawn(&self, work: LocalBoxFuture<'static, ()>);
    fn add_toast(&self, toast: NewToast);
    /// `reportRendererFailure`
    fn report_failure(&self, area: &'static str, operation: &'static str, error: &CaughtError);
    /// `useProjectStore().openProject`, whose answer nobody reads.
    fn open_project(&self, project_id: &str);
    /// `useBoardStore().loadArchivedTasks`. It ends the same way when the tasks could not be read.
    fn load_archived_tasks(&self) -> LocalBoxFuture<'static, ()>;
    /// `useBoardStore().showBoardOfTask`
    fn show_board_of_task(&self, task_id: &str);
    /// `useSessionStore().setDetailTaskId`
    fn set_detail_task_id(&self, task_id: Option<&str>);
    /// `useSessionStore().setConversationSessionId(null)`
    fn clear_conversation(&self);
    /// `useSessionStore().resumeOnOpen`
    fn resume_on_open(&self, task_id: &str, project_id: &str);
    /// `useSessionStore().setBrowserOpen`
    fn set_browser_open(&self, owner_key: &str, open: bool, options: &BrowserOpenOptions);
    /// `closeBrowserForTask`: the page of a task ends for good. The project is the one of the task.
    fn close_browser_for_task(&self, task_id: &str, project_id: &str);
    /// `useConfigStore().saveWorkspaceForProject`
    fn save_workspace_for_project(&self, project_id: &str, workspace: SerializedWorkspace);
    /// `useConfigStore().flushWorkspaceForProject`: it is saved when this returns.
    fn flush_workspace_for_project(&self, project_id: &str, workspace: SerializedWorkspace);
}

/// [`WindowsHost`] over the stores of the app.
#[derive(Clone)]
pub struct AppHost {
    pub core: Core,
    pub window: Rc<dyn Window>,
    pub board: Board,
    pub sessions: Sessions,
    pub replica: SessionReplica,
    pub configs: Configs,
    pub projects: Projects,
    pub toasts: Toasts,
}

impl WindowsHost for AppHost {
    fn now(&self) -> i64 {
        self.window.now()
    }

    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.window.spawn(work);
    }

    fn add_toast(&self, toast: NewToast) {
        self.toasts.add_toast(toast);
    }

    fn report_failure(&self, area: &'static str, operation: &'static str, error: &CaughtError) {
        self.window.report_failure(area, operation, error);
    }

    fn open_project(&self, project_id: &str) {
        drop(self.projects.open_project(project_id));
    }

    fn load_archived_tasks(&self) -> LocalBoxFuture<'static, ()> {
        self.board.load_archived_tasks().map(drop).boxed_local()
    }

    fn show_board_of_task(&self, task_id: &str) {
        self.board.show_board_of_task(task_id);
    }

    fn set_detail_task_id(&self, task_id: Option<&str>) {
        self.replica
            .set_detail_task_id(task_id, DetailOptions::default());
    }

    fn clear_conversation(&self) {
        self.replica.set_conversation_session_id(None, None);
    }

    fn resume_on_open(&self, task_id: &str, project_id: &str) {
        self.replica.resume_on_open(task_id, Some(project_id));
    }

    fn set_browser_open(&self, owner_key: &str, open: bool, options: &BrowserOpenOptions) {
        self.sessions.set_browser_open(owner_key, open, options);
    }

    fn close_browser_for_task(&self, task_id: &str, project_id: &str) {
        let (task_id, project_id) = (task_id.to_owned(), Some(project_id.to_owned()));
        drop(close_browser_for_task(
            &self.core,
            &self.window,
            &self.sessions,
            task_id,
            project_id,
        ));
    }

    fn save_workspace_for_project(&self, project_id: &str, workspace: SerializedWorkspace) {
        self.configs
            .save_workspace_for_project(project_id, workspace);
    }

    fn flush_workspace_for_project(&self, project_id: &str, workspace: SerializedWorkspace) {
        self.configs
            .flush_workspace_for_project(project_id, workspace);
    }
}

/// The parts of a [`WindowsApp`].
pub struct WindowsParts {
    /// [`window_managers`](crate::window_managers), so that a live update keeps them.
    pub layers: WindowManagers,
    pub host: Rc<dyn WindowsHost>,
    /// What a window shows that the app connects, most of it from other crates.
    pub views: Rc<dyn WindowViews>,
    pub core: Core,
    pub pushes: Rc<dyn Pushes>,
    pub timers: Rc<dyn Timers>,
    pub closing: Rc<WindowClosing>,
    /// Tells the terminals of a new size, with the gate that holds them during a drag.
    pub resizes: WindowTerminalResizes,
    /// Has the terminals keep their picture over a change of the layout. A page has one, for all that resizes them.
    pub layouts: Rc<TerminalLayouts<PageElement>>,
    /// Which dialogs and menus are open.
    pub overlays: OverlayGate,
    pub board: Store<BoardState>,
    pub sessions: Store<SessionState>,
    pub configs: Store<ConfigState>,
    pub projects: Store<ProjectsState>,
    pub pop_outs: Store<PopOutState>,
}

/// The app, as the windows see it. A clone is the same one.
#[derive(Clone)]
pub struct WindowsApp(Rc<WindowsParts>);

impl PartialEq for WindowsApp {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Deref for WindowsApp {
    type Target = WindowsParts;

    fn deref(&self) -> &WindowsParts {
        &self.0
    }
}

/// Gives the app to every component below.
pub fn use_windows_app_provider(app: impl FnOnce() -> WindowsApp) -> WindowsApp {
    use_context_provider(app)
}

#[must_use]
pub fn use_windows_app() -> WindowsApp {
    use_context::<WindowsApp>()
}

impl WindowsApp {
    #[must_use]
    pub fn new(parts: WindowsParts) -> Self {
        Self(Rc::new(parts))
    }

    /// Asks the core at once. Drop what comes back when no answer is needed.
    pub fn ask<Message: Request>(
        &self,
        message: Message,
    ) -> Running<Result<Message::Answer, CaughtError>> {
        ask(&self.core, |rest| self.host.spawn(rest), message)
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

    /// The page, for a drag.
    pub(crate) fn gestures(&self) -> BrowserGestures {
        BrowserGestures {
            layouts: Rc::clone(&self.layouts),
        }
    }

    #[must_use]
    pub fn current_project_id(&self) -> Option<String> {
        self.projects.get().current_id().map(str::to_owned)
    }

    /// A task of the open project's board, finished ones included as far as they are loaded.
    #[must_use]
    pub fn board_task(&self, task_id: &str) -> Option<Shared<Task>> {
        let board = self.board.get();
        let mut tasks = board.tasks.iter().chain(board.archived_tasks.iter());
        tasks.find(|task| task.id == task_id).cloned()
    }

    /// `isTaskPoppedOut`: whether a window of its own shows the task.
    #[must_use]
    pub fn is_task_popped_out(&self, project_id: &str, task_id: &str) -> bool {
        let key = task_detail_pop_out_key(project_id, task_id);
        self.pop_outs.get().open_instance_keys.contains(&key)
    }
}
