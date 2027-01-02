//! Opens the window of the task that the session store names.
//!
//! A card, the search and a notification all only name the task. The main process then says which window of the
//! app shows it, so that a task is never open twice, and this opens it when the answer is the board.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::use_hook;
use kangentic_shared_types::{TaskDetailDestination, TaskDetailHost};
use kangentic_ui_hooks::reactive::{use_effect_with, use_store};
use kangentic_ui_stores_board::{Subscription, start};
use kangentic_window_api::messages::task_detail_ownership::{OnCloseHere, OnOpenHere, RequestOpen};

use super::window_parking::task_detail_window_input;
use crate::app::WindowsApp;
use crate::store::types::WindowContentKind;
use crate::store::window_store::{OpenWindow, WindowManager};

/// The window of the board that shows a task, hidden ones included.
pub(crate) fn find_task_window(layer: &WindowManager, task_id: &str) -> Option<String> {
    let state = layer.get();
    let mut windows = state.windows.values();
    let window = windows
        .find(|window| window.kind == WindowContentKind::TaskDetail && window.anchor == task_id);
    window.map(|window| window.id.clone())
}

/// `requestDetailOpenFromMain`
pub fn request_detail_open_from_main(app: &WindowsApp, project_id: &str, task_id: &str) {
    let answer = app.ask(RequestOpen {
        project_id: project_id.to_owned(),
        task_id: task_id.to_owned(),
        host: TaskDetailHost::Board,
    });
    let asker = app.clone();
    let work = async move {
        match answer.await {
            // Another window shows it. Without this, the next click on the card would change nothing.
            Ok(TaskDetailDestination::FocusedExisting { .. }) => {
                asker.host.set_detail_task_id(None)
            }
            Ok(TaskDetailDestination::OpenHere { .. }) => {}
            Err(error) => {
                tracing::error!(error = error.message, "a task's window did not open");
                asker.host.report_failure("task_detail", "open", &error);
            }
        }
    };
    drop(start(|rest| app.host.spawn(rest), work));
}

/// What [`use_task_detail_window_bridge`] does, and the window it opened last.
pub struct TaskDetailWindowBridge {
    app: WindowsApp,
    window_id: RefCell<Option<String>>,
}

impl TaskDetailWindowBridge {
    #[must_use]
    pub fn new(app: WindowsApp) -> Rc<Self> {
        Rc::new(Self {
            app,
            window_id: RefCell::default(),
        })
    }

    fn open_window_for(&self, project_id: &str, task_id: &str) {
        let app = &self.app;
        if app.current_project_id().as_deref() != Some(project_id) {
            // The board has only the open project's tasks. Once the other one is open, the task is asked for again.
            app.sessions
                .set(|state| state.pending_open_task_id = Some(task_id.to_owned()));
            app.host.open_project(project_id);
            return;
        }
        self.show_board_of_opened_task(task_id);
        let layer = &app.layers.board;
        if let Some(id) = find_task_window(layer, task_id) {
            if layer.get().window(&id).is_some_and(|window| window.parked) {
                layer.unpark_window(&id);
            } else {
                layer.focus_window(&id);
            }
            self.window_id.replace(Some(id));
            return;
        }
        let Some(task) = app.board_task(task_id) else {
            return;
        };
        let id = layer.open_window(OpenWindow {
            initial_edit: app.sessions.get().detail_task_initial_edit,
            ..task_detail_window_input(app, &task)
        });
        self.window_id.replace(Some(id));
    }

    /// Brings up the board of a task that the person opened, so that its card is on the screen under its window. A
    /// window that comes back with its project moves no board. A task that is not loaded yet keeps the request.
    pub fn show_board_of_opened_task(&self, task_id: &str) {
        let app = &self.app;
        let is_asked = {
            let sessions = app.sessions.get();
            let request = sessions.task_board_request.as_ref();
            request.is_some_and(|request| request.task_id == task_id)
        };
        if is_asked && app.board_task(task_id).is_some() {
            app.sessions.set(|state| state.task_board_request = None);
            app.host.show_board_of_task(task_id);
        }
    }

    /// The board has only the newest finished tasks until something asks for the others.
    fn open_when_loaded(self: &Rc<Self>, project_id: &str, task_id: &str) {
        let app = &self.app;
        let is_here = app.current_project_id().as_deref() == Some(project_id);
        if !is_here || app.board_task(task_id).is_some() || app.board.get().archived_fully_loaded {
            self.open_window_for(project_id, task_id);
            return;
        }
        let loaded = app.host.load_archived_tasks();
        let (bridge, project_id, task_id) =
            (Rc::clone(self), project_id.to_owned(), task_id.to_owned());
        let work = async move {
            loaded.await;
            if bridge.app.current_project_id().as_deref() == Some(project_id.as_str()) {
                bridge.open_window_for(&project_id, &task_id);
            }
        };
        drop(start(|rest| app.host.spawn(rest), work));
    }

    /// Opens and closes what the main process says, until what comes back is dropped. The Agent Monitor and the
    /// Workflows page of this window hear the same messages, each with their own name in them.
    pub fn follow(self: &Rc<Self>) -> Subscription {
        let bridge = Rc::clone(self);
        let opens = self.app.hear(move |open: OnOpenHere| {
            if open.host == TaskDetailHost::Board {
                bridge.open_when_loaded(&open.project_id, &open.task_id);
            }
        });
        let layer = self.app.layers.board.clone();
        let closes = self.app.hear(move |close: OnCloseHere| {
            if close.host != TaskDetailHost::Board {
                return;
            }
            if let Some(id) = find_task_window(&layer, &close.task_id) {
                layer.close_window(&id);
            }
        });
        Subscription::new(move || drop((opens, closes)))
    }

    /// The session store names another task, or none.
    pub fn task_named(&self, task_id: Option<&str>) {
        let Some(task_id) = task_id else {
            self.window_id.replace(None);
            return;
        };
        if let Some(project_id) = self.app.current_project_id() {
            request_detail_open_from_main(&self.app, &project_id, task_id);
        }
    }

    /// Takes the name back once the person has closed the window, so that the next click on the card opens it again.
    /// A window that is hidden counts as closed.
    pub fn windows_changed(&self, task_id: Option<&str>) {
        let id = self.window_id.borrow().clone();
        let (Some(_), Some(id)) = (task_id, id) else {
            return;
        };
        let windows = self.app.layers.board.get();
        if windows.window(&id).is_none_or(|window| window.parked) {
            self.window_id.replace(None);
            self.app.host.set_detail_task_id(None);
        }
    }
}

pub fn use_task_detail_window_bridge(app: &WindowsApp) {
    let bridge = use_hook(|| TaskDetailWindowBridge::new(app.clone()));
    let task_id = use_store(&app.sessions, |state| state.detail_task_id.clone());
    let windows = use_store(app.layers.board.store(), |state| state.windows.clone());
    let follows = Rc::clone(&bridge);
    use_effect_with((), move |()| Some(follows.follow()));
    // A task whose window is up already names no other task, and its board still has to come up.
    let request = use_store(&app.sessions, |state| state.task_board_request.clone());
    let asked = Rc::clone(&bridge);
    use_effect_with(request, move |request| {
        if let Some(request) = request {
            asked.show_board_of_opened_task(&request.task_id);
        }
        None
    });
    let named = Rc::clone(&bridge);
    use_effect_with(task_id.clone(), move |task_id| {
        named.task_named(task_id.as_deref());
        None
    });
    use_effect_with((windows, task_id), move |(_, task_id)| {
        bridge.windows_changed(task_id.as_deref());
        None
    });
}
