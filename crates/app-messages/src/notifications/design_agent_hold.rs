//! `design-agent-hold.ts`: a notice that a task's agent waits stays back while the task's Design agent works.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fmt;
use std::rc::{Rc, Weak};

use indexmap::IndexMap;
use kangentic_pty_sessions::events::{EventKind, Subscription};
use kangentic_shared_domain::sessions::{is_working_design_agent, waits_after_its_turn};
use kangentic_shared_types::{ActivityState, Session};

use super::Soon;
use crate::app::{Background, WatchedSessions};

/// `RELEASE_EVENTS`
const RELEASE_EVENTS: [EventKind; 2] = [EventKind::Activity, EventKind::Exit];

/// `tasksWithWorkingDesignAgent`
#[must_use]
pub fn tasks_with_working_design_agent(
    sessions: &[Session],
    activity: &IndexMap<String, ActivityState>,
) -> HashSet<String> {
    let working = sessions
        .iter()
        .filter(|session| is_working_design_agent(*session, activity.get(&session.id).copied()));
    working
        .filter_map(|session| session.design_agent_for.clone().flatten())
        .collect()
}

/// Sends the notice that was held.
pub type SendNotice = Rc<dyn Fn()>;

/// `DesignAgentHold`. Each one who sends notices has its own, with one notice for a session.
pub struct DesignAgentHold {
    this: Weak<Self>,
    sessions: Rc<dyn WatchedSessions>,
    background: Rc<dyn Background>,
    held: RefCell<IndexMap<String, SendNotice>>,
    listening: RefCell<Vec<Subscription>>,
    soon: Rc<Soon>,
    is_disposed: Cell<bool>,
}

impl DesignAgentHold {
    #[must_use]
    pub fn new(sessions: Rc<dyn WatchedSessions>, background: Rc<dyn Background>) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            sessions,
            background,
            held: RefCell::default(),
            listening: RefCell::default(),
            soon: Rc::default(),
            is_disposed: Cell::new(false),
        })
    }

    /// `hold`: whether the notice is held. The first one of a session stays, unless the new one `replaces` it.
    pub fn hold(&self, session_id: &str, send_notice: SendNotice, replaces: bool) -> bool {
        if self.is_disposed.get() {
            return false;
        }
        let Some(session) = self.sessions.get(session_id) else {
            return false;
        };
        if session.transient == Some(true) || !self.working_tasks().contains(&session.task_id) {
            return false;
        }
        if self.held.borrow().is_empty() {
            self.listen();
        }
        let mut held = self.held.borrow_mut();
        if replaces || !held.contains_key(session_id) {
            held.insert(session_id.to_owned(), send_notice);
        }
        true
    }

    fn working_tasks(&self) -> HashSet<String> {
        tasks_with_working_design_agent(&self.sessions.list(), &self.sessions.activity())
    }

    fn listen(&self) {
        let events = self.sessions.events();
        let listening = RELEASE_EVENTS.map(|kind| {
            let hold = self.this.clone();
            events.on(kind, move |_| {
                if let Some(hold) = hold.upgrade() {
                    hold.release_soon();
                }
            })
        });
        self.listening.replace(listening.into());
    }

    fn release_soon(&self) {
        if self.is_disposed.get() {
            return;
        }
        let hold = self.this.clone();
        self.soon.ask(&*self.background, move || {
            if let Some(hold) = hold.upgrade() {
                hold.release();
            }
        });
    }

    fn release(&self) {
        let working = self.working_tasks();
        let activity = self.sessions.activity();
        let held: Vec<(String, SendNotice)> = {
            let held = self.held.borrow();
            held.iter()
                .map(|(session_id, send)| (session_id.clone(), send.clone()))
                .collect()
        };
        for (session_id, send_notice) in held {
            let session = self.sessions.get(&session_id);
            let status = session.as_ref().map(|session| session.status);
            let waits = waits_after_its_turn(status, activity.get(&session_id).copied());
            if waits && session.is_some_and(|session| working.contains(&session.task_id)) {
                continue;
            }
            self.held.borrow_mut().shift_remove(&session_id);
            if waits {
                send_notice();
            }
        }
        if self.held.borrow().is_empty() {
            drop(self.listening.take());
        }
    }

    pub fn dispose(&self) {
        if self.is_disposed.replace(true) {
            return;
        }
        self.soon.call_off();
        drop(self.held.take());
        drop(self.listening.take());
    }
}

impl fmt::Debug for DesignAgentHold {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let held = self.held.borrow().len();
        formatter
            .debug_struct("DesignAgentHold")
            .field("held", &held)
            .finish_non_exhaustive()
    }
}
