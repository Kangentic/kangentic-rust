//! What the windows are told of a session as it goes. The news of a session that nobody looks at wait, and go
//! together.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_pty_lifecycle::session_row::Grid;
use kangentic_shared_types::{
    ActivityReason, ActivityState, PtyResizeOrigin, SessionEvent, SessionUsage, ipc,
};
use serde_json::{Value, json};

use super::{AppSessions, mark_own_call_idle};

/// `BACKGROUND_FLUSH_MS`
const HELD_BACK_FOR: Duration = Duration::from_secs(2);

/// The news of sessions that no page shows.
#[derive(Default)]
pub(super) struct HeldBack {
    /// The last usage of each session, with its project.
    usage: RefCell<IndexMap<String, (Value, Option<String>)>>,
    /// The session, what happened, and its project.
    events: RefCell<Vec<(String, Value, Option<String>)>>,
    has_timer: Cell<bool>,
}

impl HeldBack {
    pub(super) fn forget(&self, session_id: &str) {
        self.usage.borrow_mut().shift_remove(session_id);
        self.events.borrow_mut().retain(|(id, ..)| id != session_id);
    }
}

impl AppSessions {
    fn push_held_back_soon(self: &Rc<Self>) {
        if self.held_back.has_timer.replace(true) {
            return;
        }
        let app = self.clone();
        self.parts
            .timers
            .after(HELD_BACK_FOR, move || app.push_held_back());
    }

    /// `flushBackgroundBuffer`. A timer that is set runs all the same, as in the original.
    pub(super) fn push_held_back(&self) {
        self.held_back.has_timer.set(false);
        let windows = &self.parts.windows;
        if windows.is_closed() {
            return;
        }
        for (session_id, (usage, project_id)) in self.held_back.usage.take() {
            windows.broadcast(
                ipc::SESSION_USAGE,
                &[json!(session_id), usage, json!(project_id)],
            );
        }
        for (session_id, event, project_id) in self.held_back.events.take() {
            windows.send(
                ipc::SESSION_EVENT,
                &[json!(session_id), event, json!(project_id)],
            );
        }
    }

    /// `pty-resize`
    pub(super) fn resized(&self, session_id: &str, grid: Grid, origin: PtyResizeOrigin) {
        let windows = &self.parts.windows;
        if !windows.is_closed() {
            let values = [
                json!(session_id),
                json!(grid.cols),
                json!(grid.rows),
                json!(origin),
            ];
            windows.broadcast(ipc::SESSION_PTY_RESIZED, &values);
        }
        self.parts.kept.grid(session_id, grid, origin);
    }

    /// `first-output`
    pub(super) fn printed_first(&self, session_id: &str) {
        let windows = &self.parts.windows;
        if !windows.is_closed() {
            let project_id = self.parts.sessions.project_of(session_id);
            windows.broadcast(
                ipc::SESSION_FIRST_OUTPUT,
                &[json!(session_id), json!(project_id)],
            );
        }
    }

    /// `usage`
    pub(super) fn used(self: &Rc<Self>, session_id: &str, usage: &SessionUsage) {
        let parts = &self.parts;
        parts.kept.path_of_usage(session_id, usage);
        if parts.windows.is_closed() {
            return;
        }
        let project_id = parts.sessions.project_of(session_id);
        if parts.sessions.is_focused(session_id) {
            let values = [json!(session_id), json!(usage), json!(project_id)];
            parts.windows.broadcast(ipc::SESSION_USAGE, &values);
            return;
        }
        let mut held = self.held_back.usage.borrow_mut();
        held.insert(session_id.to_owned(), (json!(usage), project_id));
        drop(held);
        self.push_held_back_soon();
    }

    /// `event`
    pub(super) fn push_event(self: &Rc<Self>, session_id: &str, event: &SessionEvent) {
        let parts = &self.parts;
        if parts.windows.is_closed() {
            return;
        }
        let project_id = parts.sessions.project_of(session_id);
        if parts.sessions.is_focused(session_id) {
            let values = [json!(session_id), json!(event), json!(project_id)];
            parts.windows.send(ipc::SESSION_EVENT, &values);
            return;
        }
        let mut held = self.held_back.events.borrow_mut();
        held.push((session_id.to_owned(), json!(event), project_id));
        drop(held);
        self.push_held_back_soon();
    }

    fn push_activity(
        &self,
        session_id: &str,
        state: ActivityState,
        reason: Option<&ActivityReason>,
    ) {
        let sessions = &self.parts.sessions;
        let values = [
            json!(session_id),
            json!(state),
            json!(reason),
            json!(sessions.project_of(session_id)),
            json!(sessions.task_of(session_id)),
        ];
        self.parts.windows.broadcast(ipc::SESSION_ACTIVITY, &values);
    }

    /// `activity-reason`
    pub(super) fn reason_changed(
        &self,
        session_id: &str,
        state: ActivityState,
        reason: &ActivityReason,
    ) {
        if !self.parts.windows.is_closed() {
            self.push_activity(session_id, state, Some(reason));
        }
    }

    /// `activity`. The end of a turn is also when a task may have a new pull request.
    pub(super) fn activity_changed(
        &self,
        session_id: &str,
        state: ActivityState,
        reason: Option<&ActivityReason>,
    ) {
        let parts = &self.parts;
        if parts.windows.is_closed() {
            return;
        }
        let reason = reason
            .map(|reason| mark_own_call_idle(&*parts.own_calls, session_id, state, reason.clone()));
        self.push_activity(session_id, state, reason.as_ref());
        if state != ActivityState::Idle {
            return;
        }
        let task_id = parts
            .sessions
            .task_of(session_id)
            .filter(|id| !id.is_empty());
        let session = parts.sessions.get(session_id);
        if let Some((task_id, project_id)) = task_id.zip(self.project_of(session_id))
            && session.is_some_and(|session| session.transient != Some(true))
        {
            parts.pull_requests.link_when_due(&task_id, &project_id);
        }
    }
}
