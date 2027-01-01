//! Terminals whose agent was asked to exit and has a moment to do so.
//!
//! An agent that is ended in its first seconds can leave its own state broken, so a young one that is typed
//! into gets its exit keys and [`KILL_GRACE_MS`]. Its terminal waits here and not on the session's row, which
//! lets go of it at once: nothing that happens to the row can then cut the time short.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::{Rc, Weak};
use std::time::Duration;

use indexmap::IndexMap;
use jiff::tz::TimeZone;
use kangentic_activity_tracking::{TimerId, Timers};
use kangentic_shared_domain::js;

use super::pty_kill::safe_kill_pty;
use crate::pty_handle::{PtyDisposable, PtyHandle, PtyId};

/// How long after its exit keys an agent is ended.
pub const KILL_GRACE_MS: f64 = KILL_GRACE.as_secs_f64() * 1_000.0;
/// The time a young agent has to exit by itself, and a terminal after its kill.
pub const KILL_GRACE: Duration = Duration::from_millis(1_500);

/// How long after its first full-screen frame a session is still young.
pub const YOUNG_AFTER_ALT_SCREEN_MS: f64 = 12_000.0;

/// How long after its start a session with no full-screen frame is still young.
pub const YOUNG_SINCE_SPAWN_MS: f64 = 60_000.0;

/// How long a terminal that was ended is still listed when nobody reports its exit.
pub const AWAITING_EXIT_LISTING_MS: u64 = 10_000;

/// Whether an agent may still be starting, so that its end has to wait for its exit keys. A `started_at` that
/// is no date counts as young, because the wait costs less than a wrong end.
#[must_use]
#[expect(clippy::cast_precision_loss, reason = "a moment is within 2^53")]
pub fn is_young_session(started_at: &str, alt_screen_entered_at: Option<f64>, now_ms: f64) -> bool {
    if let Some(entered_at) = alt_screen_entered_at {
        return now_ms - entered_at < YOUNG_AFTER_ALT_SCREEN_MS;
    }
    js::parse_date(started_at, &TimeZone::system())
        .is_none_or(|started_at| now_ms - (started_at as f64) < YOUNG_SINCE_SPAWN_MS)
}

/// A terminal to end after the grace.
pub struct DeferredKill {
    pub session_id: String,
    /// The task the session ran for, so that a cleanup of the task can wait for this terminal.
    pub task_id: Option<String>,
    pub pty: Rc<dyn PtyHandle>,
    /// The shell's process id, read before the row let go of the terminal.
    pub pid: Option<u32>,
    /// The terminal's subscriptions. They stay on, and end only when the app quits.
    pub disposables: Vec<PtyDisposable>,
}

struct Parked {
    session_id: String,
    pty: Rc<dyn PtyHandle>,
    pid: Option<u32>,
    timer: TimerId,
    disposables: Vec<PtyDisposable>,
}

impl Parked {
    fn known_pid(&self) -> Option<u32> {
        self.pid.filter(|pid| *pid > 0)
    }
}

struct AwaitingExit {
    task_id: Option<String>,
    /// Set once the terminal was ended.
    expiry: Option<TimerId>,
}

/// What [`DeferredKillRegistry::flush_all`] ended.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeferredKillFlushReport {
    /// The process ids that are known.
    pub pids: Vec<u32>,
    /// Every terminal, also one without a known process id.
    pub count: usize,
}

/// The terminals that wait for their end.
pub struct DeferredKillRegistry {
    this: Weak<Self>,
    timers: Rc<Timers>,
    parked: RefCell<IndexMap<PtyId, Parked>>,
    /// The sessions whose terminal has not reported its exit. A process can take a while to go after its end.
    awaiting_exit: RefCell<IndexMap<String, AwaitingExit>>,
}

impl DeferredKillRegistry {
    #[must_use]
    pub fn new(timers: Rc<Timers>) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            timers,
            parked: RefCell::default(),
            awaiting_exit: RefCell::default(),
        })
    }

    /// Ends the terminal after the grace. The caller has sent its exit keys. A terminal that waits already
    /// keeps its time.
    pub fn schedule(&self, kill: DeferredKill) {
        let pty_id = kill.pty.pty_id();
        if self.parked.borrow().contains_key(&pty_id) {
            return;
        }
        let awaiting = AwaitingExit {
            task_id: kill.task_id,
            expiry: None,
        };
        let previous = self
            .awaiting_exit
            .borrow_mut()
            .insert(kill.session_id.clone(), awaiting);
        if let Some(expiry) = previous.and_then(|previous| previous.expiry) {
            self.timers.clear(expiry);
        }
        let this = self.this.clone();
        let timer = self.timers.after(KILL_GRACE, move || {
            if let Some(this) = this.upgrade() {
                this.end(pty_id);
            }
        });
        let parked = Parked {
            session_id: kill.session_id,
            pty: kill.pty,
            pid: kill.pid,
            timer,
            disposables: kill.disposables,
        };
        self.parked.borrow_mut().insert(pty_id, parked);
    }

    fn end(&self, pty_id: PtyId) {
        let Some(parked) = self.parked.borrow_mut().shift_remove(&pty_id) else {
            return;
        };
        safe_kill_pty(&*parked.pty);
        let mut awaiting_exit = self.awaiting_exit.borrow_mut();
        let Some(awaiting) = awaiting_exit.get_mut(&parked.session_id) else {
            return;
        };
        if awaiting.expiry.is_some() {
            return;
        }
        let this = self.this.clone();
        let listing = Duration::from_millis(AWAITING_EXIT_LISTING_MS);
        awaiting.expiry = Some(self.timers.after(listing, move || {
            if let Some(this) = this.upgrade() {
                this.awaiting_exit
                    .borrow_mut()
                    .shift_remove(&parked.session_id);
            }
        }));
    }

    /// The session's terminal exited by itself. Answers whether one waited.
    pub fn cancel(&self, session_id: &str) -> bool {
        let mut cancelled = false;
        self.parked.borrow_mut().retain(|_, parked| {
            let is_other = parked.session_id != session_id;
            if !is_other {
                self.timers.clear(parked.timer);
                cancelled = true;
            }
            is_other
        });
        let awaiting = self.awaiting_exit.borrow_mut().shift_remove(session_id);
        if let Some(expiry) = awaiting.and_then(|awaiting| awaiting.expiry) {
            self.timers.clear(expiry);
        }
        cancelled
    }

    /// The sessions of these tasks whose terminal has not reported its exit.
    #[must_use]
    pub fn sessions_awaiting_exit(&self, task_ids: &HashSet<String>) -> Vec<String> {
        let awaiting_exit = self.awaiting_exit.borrow();
        awaiting_exit
            .iter()
            .filter(|(_, awaiting)| {
                awaiting
                    .task_id
                    .as_ref()
                    .is_some_and(|task_id| task_ids.contains(task_id))
            })
            .map(|(session_id, _)| session_id.clone())
            .collect()
    }

    /// Whether this terminal is still inside its grace: its exit keys were sent, and its end was not.
    #[must_use]
    pub fn is_parked(&self, pty_id: PtyId) -> bool {
        self.parked.borrow().contains_key(&pty_id)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.parked.borrow().len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.parked.borrow().is_empty()
    }

    /// The known process ids of the terminals that wait.
    #[must_use]
    pub fn pending_pids(&self) -> Vec<u32> {
        self.parked
            .borrow()
            .values()
            .filter_map(Parked::known_pid)
            .collect()
    }

    /// Ends every subscription, and no terminal.
    pub fn detach_all_listeners(&self) {
        let disposables: Vec<PtyDisposable> = self
            .parked
            .borrow_mut()
            .values_mut()
            .flat_map(|parked| std::mem::take(&mut parked.disposables))
            .collect();
        for dispose in disposables {
            dispose();
        }
    }

    /// Ends every terminal that waits now, and its subscriptions first.
    pub fn flush_all(&self) -> DeferredKillFlushReport {
        let parked = self.parked.take();
        let mut report = DeferredKillFlushReport::default();
        for mut parked in parked.into_values() {
            self.timers.clear(parked.timer);
            for dispose in std::mem::take(&mut parked.disposables) {
                dispose();
            }
            safe_kill_pty(&*parked.pty);
            report.count += 1;
            report.pids.extend(parked.known_pid());
        }
        report
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use serde::Deserialize;
    use serde_json::{Value, json};

    use super::*;
    use crate::testing::clock::ManualClock;
    use crate::testing::log::StoryLog;
    use crate::testing::pty::FakePty;

    #[test]
    fn a_session_is_as_young_as_in_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "young-session") {
            let started_at: String = case.argument(0);
            case.assert_returns(&is_young_session(
                &started_at,
                case.argument(1),
                case.argument(2),
            ));
        }
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    enum Step {
        Park(String, Option<String>, u64, Option<u32>, usize),
        Advance(u64),
        Cancel(String),
        Awaiting(HashSet<String>),
        Flush,
        Detach,
    }

    #[test]
    fn stories_match_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "deferred-kill") {
            let (clock, timers) = ManualClock::with_timers();
            let registry = DeferredKillRegistry::new(timers.clone());
            let log = StoryLog::default();
            let mut ptys: HashMap<u64, Rc<FakePty>> = HashMap::new();
            let mut story = Vec::new();
            for step in crate::testing::steps::<Step>(&case) {
                let answer = match step {
                    Step::Park(session_id, task_id, number, pid, listeners) => {
                        let pty = ptys.entry(number).or_insert_with(|| {
                            let (log, clock) = (log.clone(), clock.clone());
                            FakePty::ending(number, move || {
                                log.push(format!("{} kill {number}", clock.milliseconds()));
                            })
                        });
                        let dispose = |index| {
                            let log = log.clone();
                            Box::new(move || log.push(format!("dispose {number}.{index}")))
                                as PtyDisposable
                        };
                        registry.schedule(DeferredKill {
                            session_id,
                            task_id,
                            pty: pty.clone(),
                            pid,
                            disposables: (0..listeners).map(dispose).collect(),
                        });
                        Value::Null
                    }
                    Step::Advance(milliseconds) => {
                        clock.advance(&timers, milliseconds);
                        Value::Null
                    }
                    Step::Cancel(session_id) => json!(registry.cancel(&session_id)),
                    Step::Awaiting(task_ids) => json!(registry.sessions_awaiting_exit(&task_ids)),
                    Step::Flush => {
                        let report = registry.flush_all();
                        json!({ "pids": report.pids, "count": report.count })
                    }
                    Step::Detach => {
                        registry.detach_all_listeners();
                        Value::Null
                    }
                };
                let (size, pids) = (registry.len(), registry.pending_pids());
                assert_eq!(registry.is_empty(), size == 0);
                story.push(
                    json!({ "answer": answer, "calls": log.take(), "size": size, "pids": pids }),
                );
            }
            case.assert_returns(&story);
        }
    }

    #[test]
    fn a_terminal_is_parked_until_its_kill_is_sent() {
        let (clock, timers) = ManualClock::with_timers();
        let registry = DeferredKillRegistry::new(timers.clone());
        registry.schedule(DeferredKill {
            session_id: "session-1".to_owned(),
            task_id: None,
            pty: FakePty::ending(7, || {}),
            pid: None,
            disposables: Vec::new(),
        });
        assert!(registry.is_parked(PtyId(7)));
        assert!(!registry.is_parked(PtyId(8)));
        clock.advance(&timers, 1_499);
        assert!(registry.is_parked(PtyId(7)));
        clock.advance(&timers, 1);
        assert!(!registry.is_parked(PtyId(7)));
    }
}
