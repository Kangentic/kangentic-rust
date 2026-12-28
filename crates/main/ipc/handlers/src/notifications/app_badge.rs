//! `app-badge.ts`: how many agents wait for the user, over all projects.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::{Rc, Weak};

use kangentic_pty_sessions::events::{EventKind, ManagerEvent, Subscription};
use kangentic_shared_domain::activity_engine::requires_user_interaction;
use kangentic_shared_domain::sessions::is_design_agent_session;
use kangentic_shared_types::{ActivityReason, ActivityState, NotificationConfig, SessionStatus};

use super::Soon;
use super::design_agent_hold::tasks_with_working_design_agent;
use crate::app::{Background, WatchedSessions};

/// `RECOUNT_EVENTS`
const RECOUNT_EVENTS: [EventKind; 5] = [
    EventKind::Activity,
    EventKind::Exit,
    EventKind::SessionChanged,
    EventKind::SessionRemoved,
    EventKind::HostLost,
];

/// Whether something holds of a task, by its project and its id.
pub type OfTask = Rc<dyn Fn(&str, &str) -> bool>;
/// Whether something holds of a session.
pub type OfSession = Rc<dyn Fn(&str) -> bool>;

/// `AppBadgeOptions`
#[derive(Clone)]
pub struct AppBadgeParts {
    pub sessions: Rc<dyn WatchedSessions>,
    pub background: Rc<dyn Background>,
    pub notification_config: Rc<dyn Fn() -> NotificationConfig>,
    pub is_in_own_call: OfSession,
    pub is_workflow_step_task: OfTask,
    pub show: Rc<dyn Fn(usize)>,
}

/// `AppBadge`
pub struct AppBadge {
    this: Weak<Self>,
    parts: AppBadgeParts,
    shown_count: Cell<usize>,
    soon: Rc<Soon>,
    listening: RefCell<Vec<Subscription>>,
    is_started: Cell<bool>,
    is_disposed: Cell<bool>,
}

impl AppBadge {
    #[must_use]
    pub fn new(parts: AppBadgeParts) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            parts,
            shown_count: Cell::new(0),
            soon: Rc::default(),
            listening: RefCell::default(),
            is_started: Cell::new(false),
            is_disposed: Cell::new(false),
        })
    }

    pub fn start(&self) {
        if self.is_disposed.get() || self.is_started.replace(true) {
            return;
        }
        let events = self.parts.sessions.events();
        let mut listening = Vec::new();
        for kind in RECOUNT_EVENTS {
            let badge = self.this.clone();
            listening.push(events.on(kind, move |_| {
                if let Some(badge) = badge.upgrade() {
                    badge.refresh();
                }
            }));
        }
        let badge = self.this.clone();
        listening.push(events.on(EventKind::ActivityReason, move |event| {
            // A long turn sends about 180 of these, and none of them changes the count.
            if let ManagerEvent::ActivityReason { activity, .. } = event
                && requires_user_interaction(Some(*activity))
                && let Some(badge) = badge.upgrade()
            {
                badge.refresh();
            }
        }));
        self.listening.replace(listening);
        self.refresh();
    }

    /// Counts again once the caller has returned, and once for a burst of calls.
    pub fn refresh(&self) {
        if self.is_disposed.get() {
            return;
        }
        let badge = self.this.clone();
        self.soon.ask(&*self.parts.background, move || {
            if let Some(badge) = badge.upgrade() {
                badge.recount();
            }
        });
    }

    fn recount(&self) {
        let count = self.waiting_count();
        if self.shown_count.replace(count) != count {
            (self.parts.show)(count);
        }
    }

    fn waiting_count(&self) -> usize {
        let config = (self.parts.notification_config)();
        if config.muted || !config.app_badge {
            return 0;
        }
        let activity = self.parts.sessions.activity();
        let sessions = self.parts.sessions.list();
        let design_agent_works = tasks_with_working_design_agent(&sessions, &activity);
        let waiting = sessions.iter().filter(|session| {
            let of_workflow = session
                .workflow_id
                .iter()
                .flatten()
                .any(|id| !id.is_empty());
            if session.status != SessionStatus::Running
                || of_workflow
                || is_design_agent_session(*session)
            {
                return false;
            }
            let state = activity.get(&session.id).copied();
            if state != Some(ActivityState::Idle) {
                return requires_user_interaction(state);
            }
            if design_agent_works.contains(&session.task_id)
                || (self.parts.is_in_own_call)(&session.id)
            {
                return false;
            }
            let reason = self.parts.sessions.activity_reason(&session.id);
            let is_stopped = matches!(
                reason,
                Some(ActivityReason::Idle {
                    stopped: Some(true),
                    ..
                })
            );
            is_stopped
                || session.transient == Some(true)
                || !(self.parts.is_workflow_step_task)(&session.project_id, &session.task_id)
        });
        waiting.count()
    }

    pub fn dispose(&self) {
        if self.is_disposed.replace(true) {
            return;
        }
        self.soon.call_off();
        drop(self.listening.take());
    }
}

impl fmt::Debug for AppBadge {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppBadge")
            .field("shown_count", &self.shown_count)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for AppBadgeParts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppBadgeParts")
            .finish_non_exhaustive()
    }
}
