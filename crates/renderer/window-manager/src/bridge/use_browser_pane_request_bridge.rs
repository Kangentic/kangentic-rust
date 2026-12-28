//! Opens and closes the Browser pane of a task when an agent asks for it.
//!
//! The main process has checked the request, and then waits for the page itself. No window is shown, raised or
//! focused here: a task whose window is closed gets a hidden one, and a click on its card shows that one later.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use dioxus::prelude::use_hook;
use kangentic_artifact_viewer::bridge::messages::browser::{OnPaneCloseRequest, OnPaneOpenRequest};
use kangentic_shared_domain::browser::is_command_terminal_browser_owner;
use kangentic_shared_types::{
    BROWSER_PANE_OPEN_TIMEOUT_MS, PopOutDescriptor, PopOutTaskParams, Task,
};
use kangentic_ui_hooks::reactive::use_effect_with;
use kangentic_ui_stores_board::sessions::BrowserOpenOptions;
use kangentic_ui_stores_board::{BoardField, Subscription};
use kangentic_ui_utils_board::agent_pane_open::{BrowserPanes, apply_agent_pane_open};

use super::pane_open_action::{PaneOpenAction, PaneOpenFacts, resolve_pane_open_action};
use super::use_task_detail_window_bridge::find_task_window;
use super::window_parking::{monitor_mounts_detail, task_detail_window_input};
use crate::app::WindowsApp;
use crate::store::window_store::OpenWindow;

/// How long a hidden window waits for its page: a little longer than the main process does.
#[expect(clippy::cast_possible_wrap, reason = "ten seconds")]
const PARKED_GUEST_GRACE_MS: i64 = BROWSER_PANE_OPEN_TIMEOUT_MS as i64 + 2_000;
#[expect(clippy::cast_precision_loss, reason = "ten seconds")]
const BOARD_WAIT_MS: f64 = BROWSER_PANE_OPEN_TIMEOUT_MS as f64;

impl BrowserPanes for WindowsApp {
    fn is_browser_open(&self, owner_key: &str) -> bool {
        self.sessions.get().browser_open_tasks.contains(owner_key)
    }

    fn set_browser_open(&self, owner_key: &str, open: bool, hold: bool) {
        let options = BrowserOpenOptions {
            hold,
            project_id: None,
        };
        self.host.set_browser_open(owner_key, open, &options);
    }
}

fn mount_parked_detail_window(app: &WindowsApp, task: &Task) {
    // Still named, the next click on the card would change nothing, and that click is what shows this window.
    if app.sessions.get().detail_task_id.as_ref() == Some(&task.id) {
        app.host.set_detail_task_id(None);
    }
    app.layers.board.open_window(OpenWindow {
        parked: true,
        guest_pending_until: Some(app.host.now() + PARKED_GUEST_GRACE_MS),
        ..task_detail_window_input(app, task)
    });
}

/// A window that waits for its page already waits for the new one as long again.
fn renew_parked_guest_grace(app: &WindowsApp, task_id: &str) {
    if let Some(id) = find_task_window(&app.layers.board, task_id) {
        let until = app.host.now() + PARKED_GUEST_GRACE_MS;
        app.layers.board.extend_guest_grace(&id, until);
    }
}

/// Sees to a window for the pane, if it needs one. False when the board does not have the task yet.
fn host_pane(app: &WindowsApp, project_id: &str, task_id: &str) -> bool {
    let pane = PopOutDescriptor::Browser(PopOutTaskParams {
        task_id: task_id.to_owned(),
        project_id: project_id.to_owned(),
    });
    let action = resolve_pane_open_action(&PaneOpenFacts {
        project_id: project_id.to_owned(),
        current_project_id: app.current_project_id(),
        has_board_window: find_task_window(&app.layers.board, task_id).is_some(),
        browser_popped_out: app.pop_outs.get().is_open(&pane),
        monitor_mounts_detail: monitor_mounts_detail(&app.layers, project_id, task_id),
    });
    if action == PaneOpenAction::FlagOnly {
        return true;
    }
    let task = app.board_task(task_id);
    if let Some(task) = &task {
        mount_parked_detail_window(app, task);
    }
    task.is_some()
}

/// The tasks a pane is asked for before the board has them. A new task can take more than a second to arrive.
#[derive(Clone, Default)]
struct BoardWaits(Rc<RefCell<HashMap<String, Subscription>>>);

impl BoardWaits {
    fn end(&self, task_id: &str) {
        let wait = self.0.borrow_mut().remove(task_id);
        drop(wait);
    }

    /// `hostPaneWhenBoardHasTask`: waits as long as the main process does.
    fn start(&self, app: &WindowsApp, project_id: &str, task_id: &str) {
        let of = (project_id.to_owned(), task_id.to_owned());
        let (waits, hosts, wanted) = (self.clone(), app.clone(), of.clone());
        let board = app.board.subscribe(move |_, fields| {
            let (project_id, task_id) = &wanted;
            let has_news =
                fields.contains(&BoardField::Tasks) || fields.contains(&BoardField::ArchivedTasks);
            if has_news
                && hosts.board_task(task_id).is_some()
                && host_pane(&hosts, project_id, task_id)
            {
                waits.end(task_id);
            }
        });
        let (waits, gives_up) = (self.clone(), app.clone());
        let timer = app.later(BOARD_WAIT_MS, move || {
            let (project_id, task_id) = of;
            waits.end(&task_id);
            // The agent has been told that it failed, so the pane must not be there the next time the task opens.
            let options = BrowserOpenOptions {
                hold: false,
                project_id: Some(project_id),
            };
            gives_up.host.set_browser_open(&task_id, false, &options);
        });
        let wait = Subscription::new(move || drop((board, timer)));
        self.0.borrow_mut().insert(task_id.to_owned(), wait);
    }

    fn end_all(&self) {
        let waits = self.0.take();
        drop(waits);
    }
}

/// What [`use_browser_pane_request_bridge`] does.
#[derive(Clone)]
pub struct BrowserPaneRequests {
    app: WindowsApp,
    waits: BoardWaits,
}

impl BrowserPaneRequests {
    #[must_use]
    pub fn new(app: WindowsApp) -> Self {
        Self {
            app,
            waits: BoardWaits::default(),
        }
    }

    fn open(&self, request: &OnPaneOpenRequest) {
        let (app, project_id, task_id) = (&self.app, &request.project_id, &request.task_id);
        // The Command Terminal and a task's own window see to their own panes.
        if is_command_terminal_browser_owner(task_id) || app.is_task_popped_out(project_id, task_id)
        {
            return;
        }
        // Before the window, so that the window has the pane from its first drawing on.
        apply_agent_pane_open(task_id, request.purpose, app);
        app.sessions.set(|state| state.refresh_browser_url(task_id));
        renew_parked_guest_grace(app, task_id);
        self.waits.end(task_id);
        if !host_pane(app, project_id, task_id) {
            self.waits.start(app, project_id, task_id);
        }
    }

    fn close(&self, request: &OnPaneCloseRequest) {
        // A window that closes takes its panes along.
        if self.app.closing.is_closing() {
            return;
        }
        let options = BrowserOpenOptions {
            hold: false,
            project_id: Some(request.project_id.clone()),
        };
        for task_id in &request.task_ids {
            let is_mine = !is_command_terminal_browser_owner(task_id)
                && !self.app.is_task_popped_out(&request.project_id, task_id);
            if is_mine {
                self.app.host.set_browser_open(task_id, false, &options);
            }
        }
    }

    /// Does what the main process asks, until what comes back is dropped.
    pub fn follow(&self) -> Subscription {
        let (opens, closes, waits) = (self.clone(), self.clone(), self.waits.clone());
        let opens = self
            .app
            .hear(move |request: OnPaneOpenRequest| opens.open(&request));
        let closes = self
            .app
            .hear(move |request: OnPaneCloseRequest| closes.close(&request));
        Subscription::new(move || {
            drop((opens, closes));
            waits.end_all();
        })
    }
}

pub fn use_browser_pane_request_bridge(app: &WindowsApp) {
    let requests = use_hook(|| BrowserPaneRequests::new(app.clone()));
    use_effect_with((), move |()| Some(requests.follow()));
}
