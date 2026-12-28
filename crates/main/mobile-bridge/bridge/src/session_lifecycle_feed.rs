//! Tells the board's listeners when a task's session starts, waits, ends or goes.
//!
//! Each of them is told at once, and once more a second later, because some of what belongs to the change is
//! written only after it.
//!
//! A Command Terminal is no task. It is told as a terminal, when it starts, gets a name and ends.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::Duration;

use kangentic_activity_tracking::{TimerId, Timers};
use kangentic_protocol::events::event::BoardChange;
use kangentic_pty_sessions::events::{EventKind, Events, ManagerEvent, Subscription};
use kangentic_shared_domain::sessions::{
    is_design_agent_session, is_shell_pane_session, is_workflow_agent_session,
};
use kangentic_shared_types::{Session, SessionStatus};

use crate::board_event_bus::{BoardChanged, BoardEventBus};
use crate::phone_sessions::PhoneSessions;

const SETTLE_DELAY: Duration = Duration::from_secs(1);

/// The agent of a workflow, a shell beside an agent and a Design agent are none of a phone's business.
fn is_hidden(session: &Session) -> bool {
    is_workflow_agent_session(session)
        || is_shell_pane_session(session)
        || is_design_agent_session(session)
}

pub struct SessionLifecycleFeed {
    sessions: Rc<dyn PhoneSessions>,
    board_events: Rc<BoardEventBus>,
    timers: Rc<Timers>,
    /// The second telling of each task. Another change before it adds none.
    settling: RefCell<HashMap<String, TimerId>>,
    /// The name each Command Terminal was last told with. One that is not here was not told of yet.
    announced_labels: RefCell<HashMap<String, Option<String>>>,
    subscriptions: RefCell<Vec<Subscription>>,
    disposed: Cell<bool>,
    this: Weak<Self>,
}

impl SessionLifecycleFeed {
    #[must_use]
    pub fn new(
        sessions: Rc<dyn PhoneSessions>,
        board_events: Rc<BoardEventBus>,
        timers: Rc<Timers>,
    ) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            sessions,
            board_events,
            timers,
            settling: RefCell::default(),
            announced_labels: RefCell::default(),
            subscriptions: RefCell::default(),
            disposed: Cell::new(false),
            this: Weak::clone(this),
        })
    }

    pub fn start(&self, events: &Events) {
        if self.disposed.get() || !self.subscriptions.borrow().is_empty() {
            return;
        }
        let kinds = [
            EventKind::SessionChanged,
            EventKind::SessionRemoved,
            EventKind::Exit,
        ];
        let subscriptions = kinds.map(|kind| {
            let this = Weak::clone(&self.this);
            events.on(kind, move |event| {
                if let Some(this) = this.upgrade() {
                    this.on_event(event);
                }
            })
        });
        self.subscriptions.borrow_mut().extend(subscriptions);
    }

    fn on_event(&self, event: &ManagerEvent) {
        match event {
            ManagerEvent::SessionChanged {
                session_id,
                session,
            } => self.on_changed(session_id, session),
            ManagerEvent::SessionRemoved {
                session_id,
                session,
            } => self.on_removed(session_id, session),
            ManagerEvent::Exit { session_id, .. } => self.on_exit(session_id),
            _ => {}
        }
    }

    fn on_changed(&self, session_id: &str, session: &Session) {
        if is_hidden(session) {
            return;
        }
        if session.transient != Some(true) {
            self.task_updated(&session.project_id, &session.task_id);
            return;
        }
        // A terminal whose shell never started arrives ended. Its removal tells of it.
        if session.status == SessionStatus::Exited {
            return;
        }
        let label = session.command_terminal_label.clone().flatten();
        let before = self
            .announced_labels
            .borrow_mut()
            .insert(session_id.to_owned(), label.clone());
        if before != Some(label) {
            self.terminals_changed(&session.project_id, session_id);
        }
    }

    fn on_removed(&self, session_id: &str, session: &Session) {
        if is_hidden(session) {
            return;
        }
        if session.transient == Some(true) {
            self.announced_labels.borrow_mut().remove(session_id);
            self.terminals_changed(&session.project_id, session_id);
        } else {
            self.task_updated(&session.project_id, &session.task_id);
        }
    }

    /// The session is still held when it ends.
    fn on_exit(&self, session_id: &str) {
        if let Some(session) = self.sessions.session(session_id)
            && session.transient != Some(true)
        {
            self.task_updated(&session.project_id, &session.task_id);
        }
    }

    fn tell(&self, project_id: &str, change: BoardChange, id: &str) {
        self.board_events.emit(&BoardChanged {
            project_id: project_id.to_owned(),
            change,
            ids: vec![id.to_owned()],
        });
    }

    fn terminals_changed(&self, project_id: &str, session_id: &str) {
        if !self.disposed.get() && !project_id.is_empty() {
            self.tell(project_id, BoardChange::CommandTerminalsChanged, session_id);
        }
    }

    fn task_updated(&self, project_id: &str, task_id: &str) {
        if self.disposed.get() || project_id.is_empty() || task_id.is_empty() {
            return;
        }
        self.tell(project_id, BoardChange::TaskUpdated, task_id);
        if self.disposed.get() || self.settling.borrow().contains_key(task_id) {
            return;
        }
        let this = Weak::clone(&self.this);
        let (project, task) = (project_id.to_owned(), task_id.to_owned());
        let settle = self.timers.after(SETTLE_DELAY, move || {
            if let Some(this) = this.upgrade() {
                this.settling.borrow_mut().remove(&task);
                this.tell(&project, BoardChange::TaskUpdated, &task);
            }
        });
        self.settling
            .borrow_mut()
            .insert(task_id.to_owned(), settle);
    }

    pub fn dispose(&self) {
        self.disposed.set(true);
        self.subscriptions.take();
        for settle in self.settling.take().into_values() {
            self.timers.clear(settle);
        }
        self.announced_labels.take();
    }
}
