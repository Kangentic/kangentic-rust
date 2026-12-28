//! Which sessions have shown their first output.
//!
//! The original has one class for both processes. The host reads the output with a [`FirstOutputTracker`], and
//! the session manager notes what the host says in a [`FirstOutputWaits`], which also has the timers.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::Duration;

use indexmap::IndexSet;
use kangentic_activity_tracking::{TimerId, Timers};

/// Answers once for each session.
#[derive(Debug, Default)]
pub struct FirstOutputTracker {
    emitted: IndexSet<String>,
}

impl FirstOutputTracker {
    /// Reads a chunk, and answers `true` for the first one that counts. `is_first_output` is the agent's own
    /// test. Without one, any output counts.
    pub fn consume(
        &mut self,
        session_id: &str,
        data: &str,
        is_first_output: Option<&dyn Fn(&str) -> bool>,
    ) -> bool {
        if self.emitted.contains(session_id) {
            return false;
        }
        let is_ready =
            is_first_output.map_or(!data.is_empty(), |is_first_output| is_first_output(data));
        is_ready && self.mark_emitted(session_id)
    }

    /// Notes the first output without a chunk. `false` when it was noted before.
    pub fn mark_emitted(&mut self, session_id: &str) -> bool {
        self.emitted.insert(session_id.to_owned())
    }

    #[must_use]
    pub fn has_emitted(&self, session_id: &str) -> bool {
        self.emitted.contains(session_id)
    }

    /// The sessions with a first output, the earliest first.
    #[must_use]
    pub fn snapshot(&self) -> Vec<String> {
        self.emitted.iter().cloned().collect()
    }

    /// Forgets the session, so that its id can be used again.
    pub fn remove_session(&mut self, session_id: &str) {
        self.emitted.shift_remove(session_id);
    }

    pub fn clear(&mut self) {
        self.emitted.clear();
    }
}

/// The session manager's side: what the host reported, and how long it waits for it.
pub struct FirstOutputWaits {
    this: Weak<Self>,
    timers: Rc<Timers>,
    tracker: RefCell<FirstOutputTracker>,
    ceilings: RefCell<HashMap<String, TimerId>>,
}

impl FirstOutputWaits {
    #[must_use]
    pub fn new(timers: Rc<Timers>) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            timers,
            tracker: RefCell::default(),
            ceilings: RefCell::default(),
        })
    }

    /// Notes the session's first output, and stops waiting for it. `false` when it was noted before.
    pub fn mark_emitted(&self, session_id: &str) -> bool {
        let is_first = self.tracker.borrow_mut().mark_emitted(session_id);
        if is_first {
            self.disarm_ceiling(session_id);
        }
        is_first
    }

    /// Calls `on_ceiling` after `wait`, unless the first output comes before. Does nothing for a session that
    /// has shown output or is waited for already.
    pub fn arm_ceiling(
        &self,
        session_id: &str,
        wait: Duration,
        on_ceiling: impl FnOnce() + 'static,
    ) {
        if self.has_emitted(session_id) || self.ceilings.borrow().contains_key(session_id) {
            return;
        }
        let (this, waited_for) = (self.this.clone(), session_id.to_owned());
        let timer = self.timers.after(wait, move || {
            if let Some(this) = this.upgrade() {
                this.ceilings.borrow_mut().remove(&waited_for);
                on_ceiling();
            }
        });
        self.ceilings
            .borrow_mut()
            .insert(session_id.to_owned(), timer);
    }

    pub fn disarm_ceiling(&self, session_id: &str) {
        let timer = self.ceilings.borrow_mut().remove(session_id);
        if let Some(timer) = timer {
            self.timers.clear(timer);
        }
    }

    #[must_use]
    pub fn has_emitted(&self, session_id: &str) -> bool {
        self.tracker.borrow().has_emitted(session_id)
    }

    /// The sessions with a first output, the earliest first.
    #[must_use]
    pub fn snapshot(&self) -> Vec<String> {
        self.tracker.borrow().snapshot()
    }

    pub fn remove_session(&self, session_id: &str) {
        self.tracker.borrow_mut().remove_session(session_id);
        self.disarm_ceiling(session_id);
    }

    pub fn clear(&self) {
        self.tracker.borrow_mut().clear();
        for timer in self.ceilings.take().into_values() {
            self.timers.clear(timer);
        }
    }
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;
    use serde_json::{Value, json};

    use super::*;
    use crate::testing::clock::ManualClock;
    use crate::testing::log::StoryLog;

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    enum Step {
        Consume(String, String, bool),
        Mark(String),
        Has(String),
        Snapshot,
        Remove(String),
        Clear,
        Arm(String, u64),
        Disarm(String),
        Advance(u64),
    }

    #[test]
    fn output_is_read_as_in_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "first-output") {
            let mut tracker = FirstOutputTracker::default();
            let mut story = Vec::new();
            for step in crate::testing::steps::<Step>(&case) {
                let answer = match step {
                    Step::Consume(session_id, data, has_test) => {
                        let is_first_output = |data: &str| data.contains("\x1b[?1049h");
                        let test = has_test.then_some(&is_first_output as &dyn Fn(&str) -> bool);
                        json!(tracker.consume(&session_id, &data, test))
                    }
                    Step::Mark(session_id) => json!(tracker.mark_emitted(&session_id)),
                    Step::Has(session_id) => json!(tracker.has_emitted(&session_id)),
                    Step::Snapshot => json!(tracker.snapshot()),
                    Step::Remove(session_id) => {
                        tracker.remove_session(&session_id);
                        Value::Null
                    }
                    Step::Clear => {
                        tracker.clear();
                        Value::Null
                    }
                    _ => unreachable!(),
                };
                story.push(json!({ "answer": answer, "fired": [] }));
            }
            case.assert_returns(&story);
        }
    }

    #[test]
    fn it_is_waited_for_as_in_the_original() {
        for case in
            kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "first-output-ceiling")
        {
            let (clock, timers) = ManualClock::with_timers();
            let waits = FirstOutputWaits::new(timers.clone());
            let log = StoryLog::default();
            let mut story = Vec::new();
            for step in crate::testing::steps::<Step>(&case) {
                let mut answer = Value::Null;
                match step {
                    Step::Mark(session_id) => answer = json!(waits.mark_emitted(&session_id)),
                    Step::Has(session_id) => answer = json!(waits.has_emitted(&session_id)),
                    Step::Snapshot => answer = json!(waits.snapshot()),
                    Step::Remove(session_id) => waits.remove_session(&session_id),
                    Step::Clear => waits.clear(),
                    Step::Disarm(session_id) => waits.disarm_ceiling(&session_id),
                    Step::Advance(milliseconds) => clock.advance(&timers, milliseconds),
                    Step::Arm(session_id, wait) => {
                        let (log, clock, armed_at) =
                            (log.clone(), clock.clone(), clock.milliseconds());
                        let waited_for = session_id.clone();
                        waits.arm_ceiling(&session_id, Duration::from_millis(wait), move || {
                            log.push(format!(
                                "{} {waited_for} of {armed_at}",
                                clock.milliseconds()
                            ));
                        });
                    }
                    Step::Consume(..) => unreachable!(),
                }
                story.push(json!({ "answer": answer, "fired": log.take() }));
            }
            case.assert_returns(&story);
        }
    }
}
