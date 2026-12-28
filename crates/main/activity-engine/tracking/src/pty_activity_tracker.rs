//! What an agent is doing, read from its terminal output, for an agent whose hooks do not say.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};
use std::time::Duration;

use kangentic_shared_types::{ActivityState, IdleReason};

use crate::timers::{TimerId, Timers};

/// An agent that prints nothing for this long is idle. A working one leaves gaps under 100 ms.
const SILENCE_THRESHOLD: Duration = Duration::from_secs(3);

/// What the tracker asks its owner, and tells it. A call may call the tracker again.
pub trait PtyActivityHost {
    /// The output says the agent works.
    fn output_shows_thinking(&self, session_id: &str);

    /// Silence, or a prompt on the screen, says the agent waits.
    fn output_shows_idle(&self, session_id: &str, reason: IdleReason);

    fn activity(&self, session_id: &str) -> Option<ActivityState>;

    fn is_session_running(&self, session_id: &str) -> bool;
}

/// One tracker for all sessions.
pub struct PtyActivityTracker {
    this: Weak<Self>,
    timers: Rc<Timers>,
    host: Rc<dyn PtyActivityHost>,
    silence_timers: RefCell<HashMap<String, TimerId>>,
    suppressed: RefCell<HashSet<String>>,
}

impl PtyActivityTracker {
    #[must_use]
    pub fn new(timers: Rc<Timers>, host: Rc<dyn PtyActivityHost>) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            timers,
            host,
            silence_timers: RefCell::default(),
            suppressed: RefCell::default(),
        })
    }

    /// The session's hooks work, so its output is not read any more.
    pub fn suppress(&self, session_id: &str) {
        self.suppressed.borrow_mut().insert(session_id.to_owned());
        self.clear_timer(session_id);
    }

    #[must_use]
    pub fn is_suppressed(&self, session_id: &str) -> bool {
        self.suppressed.borrow().contains(session_id)
    }

    fn reads_output(&self, session_id: &str) -> bool {
        !self.is_suppressed(session_id) && self.host.is_session_running(session_id)
    }

    /// The terminal printed something.
    pub fn on_data(&self, session_id: &str) {
        if !self.reads_output(session_id) {
            return;
        }
        if self.host.activity(session_id) == Some(ActivityState::Idle) {
            self.host.output_shows_thinking(session_id);
        }
        self.reset_silence_timer(session_id);
    }

    /// The agent's prompt is on the screen.
    pub fn on_idle_detected(&self, session_id: &str) {
        if !self.reads_output(session_id) {
            return;
        }
        self.clear_timer(session_id);
        if self.host.activity(session_id) != Some(ActivityState::Idle) {
            self.host.output_shows_idle(session_id, IdleReason::Prompt);
        }
    }

    /// Forgets a session.
    pub fn clear_session(&self, session_id: &str) {
        self.clear_timer(session_id);
        self.suppressed.borrow_mut().remove(session_id);
    }

    /// Forgets every session.
    pub fn dispose(&self) {
        for (_, timer) in self.silence_timers.take() {
            self.timers.clear(timer);
        }
        self.suppressed.borrow_mut().clear();
    }

    fn reset_silence_timer(&self, session_id: &str) {
        self.clear_timer(session_id);
        let (this, id) = (self.this.clone(), session_id.to_owned());
        let timer = self.timers.after(SILENCE_THRESHOLD, move || {
            if let Some(tracker) = this.upgrade() {
                tracker.on_silence(&id);
            }
        });
        self.silence_timers
            .borrow_mut()
            .insert(session_id.to_owned(), timer);
    }

    fn on_silence(&self, session_id: &str) {
        self.silence_timers.borrow_mut().remove(session_id);
        if self.reads_output(session_id)
            && self.host.activity(session_id) == Some(ActivityState::Thinking)
        {
            self.host.output_shows_idle(session_id, IdleReason::Silence);
        }
    }

    fn clear_timer(&self, session_id: &str) {
        let timer = self.silence_timers.borrow_mut().remove(session_id);
        if let Some(timer) = timer {
            self.timers.clear(timer);
        }
    }
}
