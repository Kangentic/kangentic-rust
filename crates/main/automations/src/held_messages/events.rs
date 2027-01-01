//! `registerHeldMessageFlush`: what sessions do that makes held messages go out. Whoever has the session manager
//! calls these.

use std::rc::Rc;
use std::time::Duration;

use kangentic_shared_types::{Session, SessionStatus};
use kangentic_workflows::turn::turn_app::EndedTaskTurn;

use super::HeldMessages;

const FLUSH_SETTLE: Duration = Duration::from_secs(1);

impl HeldMessages {
    fn release_pending_ride(&self, session_id: &str, flush: bool) {
        let ride = self.pending_rides.borrow_mut().remove(session_id);
        if let Some(ride) = ride {
            ride.release(flush);
        }
    }

    fn end_session(&self, session_id: &str) {
        self.deferred_to_turn_end.borrow_mut().remove(session_id);
        self.woken_by_person.borrow_mut().remove(session_id);
        self.release_pending_ride(session_id, true);
        self.settle_launch_ride(session_id);
    }

    /// Hears `session-changed`.
    pub fn session_changed(self: &Rc<Self>, session_id: &str, session: &Session) {
        match session.status {
            SessionStatus::Running => {}
            SessionStatus::Queued => return,
            _ => return self.end_session(session_id),
        }
        if !self.seen_running.borrow_mut().insert(session_id.to_owned()) {
            return;
        }
        let ride = self.pending_rides.borrow_mut().remove(session_id);
        if let Some(ride) = ride {
            self.commit_once_agent_starts(&ride, session_id);
        }
        if session.transient == Some(true)
            || session.task_id.is_empty()
            || session.project_id.is_empty()
        {
            return;
        }
        let held = Rc::downgrade(self);
        let (project_id, task_id) = (session.project_id.clone(), session.task_id.clone());
        self.parts
            .messages
            .parts
            .timers
            .after(FLUSH_SETTLE, move || {
                if let Some(held) = held.upgrade() {
                    held.flush(&project_id, &task_id, false);
                }
            });
    }

    /// Hears `session-removed` and `exit`.
    pub fn session_gone(&self, session_id: &str) {
        self.seen_running.borrow_mut().remove(session_id);
        self.end_session(session_id);
    }

    /// Hears `agent-ran`.
    pub fn agent_ran(&self, session_id: &str) {
        let ride = self.launch_rides.borrow_mut().remove(session_id);
        if let Some(ride) = ride {
            ride.commit(session_id);
        }
    }

    /// Hears `turn-ended`, and with `is_held` also `turn-ended-held`: background work goes on after it.
    pub fn turn_ended(self: &Rc<Self>, turn: &EndedTaskTurn, is_held: bool) {
        if self
            .deferred_to_turn_end
            .borrow_mut()
            .remove(&turn.session_id)
        {
            self.flush(&turn.project_id, &turn.task_id, is_held);
        }
    }

    /// The app closes. What had not reached an agent waits for the next start.
    pub fn close(&self) {
        let pending = std::mem::take(&mut *self.pending_rides.borrow_mut());
        let launches = std::mem::take(&mut *self.launch_rides.borrow_mut());
        for ride in pending.into_values().chain(launches.into_values()) {
            ride.release(false);
        }
    }
}
