//! Loads the board and the backlog again when something other than this window changed them, and tells of what an
//! agent did.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::use_context;
use kangentic_i18n::t;
use kangentic_ui_helpers_text::page::{TimerId, Timers};
use kangentic_ui_stores::Subscription;
use kangentic_ui_stores::project_cache::ProjectCache;
use kangentic_ui_stores::toasts::{Callback, NewToast};
use kangentic_ui_stores::window::ToastVariant;

use crate::reactive::use_effect_with;
use crate::session_update_coalescer::{ReloadKey, SessionUpdates};
use crate::window::HooksWindow;

/// An agent can make fifty tasks at once, and the board loads once for all that come within this time.
const RELOAD_DELAY_MS: f64 = 250.0;

/// What changed. Each is one message of the main process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentChange {
    /// `tasks.onCreatedByAgent`
    TaskCreated {
        task_id: String,
        title: String,
        column_name: String,
    },
    /// `tasks.onUpdatedByAgent`
    TaskUpdated { task_id: String, title: String },
    /// `tasks.onDeletedByAgent`
    TaskDeleted { title: String },
    /// `tasks.onSessionResync`: the board puts itself right after a change of the person's own.
    SessionResync,
    /// `tasks.onPrLinkChanged`: the app found a pull request by itself.
    PrLinkChanged,
    /// `tasks.onMovedByMobile`: the person did it on their phone, and saw it there.
    MovedByMobile,
    /// `tasks.onMovedByAutomation`. A workflow can do that many times an hour.
    MovedByAutomation,
    /// `tasks.onChangedInOtherWindow`: the person did it in the monitor's window.
    ChangedInOtherWindow,
    /// `swimlanes.onUpdatedByAgent`, which also comes for a new column and for one that is gone.
    ColumnChanged { name: String },
    /// `backlog.onChangedByAgent`
    BacklogChanged,
    /// `backlog.onLabelColorsChanged`
    LabelColorsChanged,
}

/// One message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentPush {
    pub change: AgentChange,
    /// The project it is about. None means the open one.
    pub project_id: Option<String>,
}

pub trait AgentPushWindow: HooksWindow {
    /// Calls `hear` for each of the messages, until what comes back is dropped.
    fn on_agent_push(&self, hear: Rc<dyn Fn(AgentPush)>) -> Subscription;
    /// `Board::load_board`
    fn load_board(&self);
    /// `Backlog::load_backlog`
    fn load_backlog(&self);
    /// `Configs::load_config`
    fn load_config(&self);
}

/// The root makes one and gives it as a context.
#[derive(Clone)]
pub struct AgentPushPage {
    pub window: Rc<dyn AgentPushWindow>,
    pub timers: Rc<dyn Timers>,
    pub updates: SessionUpdates,
    pub projects: ProjectCache,
}

struct Following {
    page: AgentPushPage,
    board: Cell<Option<TimerId>>,
    backlog: Cell<Option<TimerId>>,
}

impl Following {
    fn cancel(&self, timer: &Cell<Option<TimerId>>) {
        if let Some(timer) = timer.take() {
            self.page.timers.clear_timeout(timer);
        }
    }

    fn reload_board_soon(self: &Rc<Self>) {
        self.cancel(&self.board);
        let this = Rc::clone(self);
        let run = Box::new(move || {
            this.board.set(None);
            let window = Rc::clone(&this.page.window);
            this.page
                .updates
                .enqueue_reload(ReloadKey::Board, move || window.load_board());
        });
        self.board
            .set(Some(self.page.timers.set_timeout(RELOAD_DELAY_MS, run)));
    }

    fn reload_backlog_soon(self: &Rc<Self>) {
        self.cancel(&self.backlog);
        let this = Rc::clone(self);
        let run = Box::new(move || {
            this.backlog.set(None);
            let window = Rc::clone(&this.page.window);
            this.page
                .updates
                .enqueue_reload(ReloadKey::Backlog, move || window.load_backlog());
        });
        self.backlog
            .set(Some(self.page.timers.set_timeout(RELOAD_DELAY_MS, run)));
    }

    fn hear(self: &Rc<Self>, push: AgentPush) {
        let page = &self.page;
        if push.change == AgentChange::LabelColorsChanged {
            let window = Rc::clone(&page.window);
            page.updates
                .enqueue_reload(ReloadKey::Config, move || window.load_config());
            // The colors are part of every project's settings.
            page.projects.invalidate_all();
            return;
        }
        let project_id = push.project_id.filter(|id| !id.is_empty());
        let open_project_id = page.window.current_project_id();
        match project_id
            .as_ref()
            .filter(|id| Some(*id) != open_project_id.as_ref())
        {
            // The next switch to that project loads it, and does not show what it was.
            Some(other_project) => page.projects.invalidate(other_project),
            None => {
                if push.change != AgentChange::BacklogChanged {
                    self.reload_board_soon();
                }
                if matches!(
                    push.change,
                    AgentChange::TaskCreated { .. }
                        | AgentChange::ChangedInOtherWindow
                        | AgentChange::BacklogChanged
                ) {
                    self.reload_backlog_soon();
                }
            }
        }
        if let Some(toast) = self.toast(push.change, project_id.or(open_project_id)) {
            page.window.add_toast(toast);
        }
    }

    /// Only what an agent did on its own account is news.
    fn toast(&self, change: AgentChange, project_id: Option<String>) -> Option<NewToast> {
        let named = |title: String, name: &str, variant| {
            NewToast::timed(variant, title, t!("\"{taskTitle}\"", taskTitle = name))
        };
        let opening = |task_id: String| {
            let window = Rc::clone(&self.page.window);
            project_id
                .clone()
                .map(|project_id| Callback::new(move || window.open_task(&project_id, &task_id)))
        };
        Some(match change {
            AgentChange::TaskCreated {
                task_id,
                title,
                column_name,
            } => {
                let message = t!(
                    "\"{taskTitle}\" in {columnName}.",
                    taskTitle = title,
                    columnName = column_name
                );
                NewToast {
                    on_open: opening(task_id),
                    ..NewToast::timed(ToastVariant::Success, t!("Task created by agent"), message)
                }
            }
            AgentChange::TaskUpdated { task_id, title } => NewToast {
                on_open: opening(task_id),
                ..named(t!("Task updated by agent"), &title, ToastVariant::Info)
            },
            AgentChange::TaskDeleted { title } => {
                named(t!("Task deleted by agent"), &title, ToastVariant::Info)
            }
            AgentChange::ColumnChanged { name } => NewToast::timed(
                ToastVariant::Info,
                t!("Column changed by agent"),
                t!("\"{swimlaneName}\"", swimlaneName = name),
            ),
            AgentChange::SessionResync
            | AgentChange::PrLinkChanged
            | AgentChange::MovedByMobile
            | AgentChange::MovedByAutomation
            | AgentChange::ChangedInOtherWindow
            | AgentChange::BacklogChanged
            | AgentChange::LabelColorsChanged => return None,
        })
    }
}

/// Follows the messages until what comes back is dropped. A load that has not started by then does not start.
#[must_use = "dropping it ends the following"]
pub fn follow_agent_pushes(page: AgentPushPage) -> Subscription {
    let following = Rc::new(Following {
        page,
        board: Cell::default(),
        backlog: Cell::default(),
    });
    let hears = Rc::clone(&following);
    let messages = following
        .page
        .window
        .on_agent_push(Rc::new(move |push| hears.hear(push)));
    Subscription::new(move || {
        following.cancel(&following.board);
        following.cancel(&following.backlog);
        drop(messages);
    })
}

/// `useAgentDrivenInvalidation`. One component calls it, the layout around every page.
pub fn use_agent_driven_invalidation() {
    let page = use_context::<AgentPushPage>();
    use_effect_with((), move |()| Some(follow_agent_pushes(page)));
}
