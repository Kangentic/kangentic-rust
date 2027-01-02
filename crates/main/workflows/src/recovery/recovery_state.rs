//! Which tasks are being helped back to work, and which moves wait: `workflow-recovery-state.ts`.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use indexmap::IndexMap;
use kangentic_activity_tracking::{TimerId, Timers};

use crate::turn::step_condition::WorkflowBlocker;

/// How long an agent's background work may hold up its task before that counts as a stall.
pub const WORKING_WAIT_MS: f64 = 60.0 * 60_000.0;

/// What the check at a turn end found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkflowStepVerdict {
    Done,
    MoveFailed,
    Working,
    Stopped,
    Waiting,
    CheckFailed,
    HumanGate,
    MoveHeld,
}

impl WorkflowStepVerdict {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::MoveFailed => "move-failed",
            Self::Working => "working",
            Self::Stopped => "stopped",
            Self::Waiting => "waiting",
            Self::CheckFailed => "check-failed",
            Self::HumanGate => "human-gate",
            Self::MoveHeld => "move-held",
        }
    }
}

/// The last verdict on a task's turn.
#[derive(Debug, Clone, PartialEq)]
pub struct RecoveryVerdict {
    pub work_serial: f64,
    pub verdict: WorkflowStepVerdict,
    pub reason: Option<String>,
    pub blockers: Vec<WorkflowBlocker>,
    pub final_line: Option<String>,
}

/// A nudge whose turn has not shown yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingNudge {
    /// Its row in the log of runs.
    pub row_id: String,
}

/// A task whose agent stopped before its step was done.
#[derive(Debug, Clone, PartialEq)]
pub struct RecoveryEntry {
    pub project_id: String,
    pub task_id: String,
    pub workflow_id: String,
    pub column_id: String,
    pub session_id: String,
    pub attempt_index: usize,
    pub counted_nudges: usize,
    pub counted_since_notice: usize,
    pub notice_sent: bool,
    /// When the recovery began, or its session was last resumed. It ends a day later. A wait at a usage limit
    /// moves it on, so that the wait does not count.
    pub started_at: f64,
    pub working_wait: bool,
    pub hold_until: Option<f64>,
    /// When an attempt last found the agent at its account's usage limit.
    pub limit_held_at: Option<f64>,
    pub verdict: Option<RecoveryVerdict>,
    pub pending_nudge: Option<PendingNudge>,
    pub last_turn_from_nudge: bool,
    pub restarted_at: Option<f64>,
    pub memory_hold_noted: bool,
    pub siblings_told_through: Option<f64>,
    pub timer: Option<TimerId>,
    pub in_flight: bool,
}

/// An entry several parts change. Two are the same entry only when `Rc::ptr_eq` says so.
pub type SharedRecovery = Rc<RefCell<RecoveryEntry>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeldMoveKind {
    Step,
    NoChanges,
    Row,
}

/// A move that waits for the agent's background work to end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldMove {
    pub column_id: String,
    pub session_id: String,
    pub kind: HeldMoveKind,
    /// The automation that asked for it, for [`HeldMoveKind::Row`].
    pub row_id: Option<String>,
    pub target_name: Option<String>,
}

/// Hears the id of a task whose recovery is forgotten.
pub type ForgetListener = Rc<dyn Fn(&str)>;

/// The entries and held moves, by task id. The app has one.
pub struct RecoveryStates {
    timers: Rc<Timers>,
    entries: RefCell<IndexMap<String, SharedRecovery>>,
    held_moves: RefCell<IndexMap<String, HeldMove>>,
    forget_listener: RefCell<Option<ForgetListener>>,
}

impl fmt::Debug for RecoveryStates {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RecoveryStates")
            .field("entries", &self.entries.borrow().len())
            .field("held_moves", &self.held_moves.borrow().len())
            .finish_non_exhaustive()
    }
}

impl RecoveryStates {
    #[must_use]
    pub fn new(timers: Rc<Timers>) -> Self {
        Self {
            timers,
            entries: RefCell::default(),
            held_moves: RefCell::default(),
            forget_listener: RefCell::default(),
        }
    }

    #[must_use]
    pub fn held_move(&self, task_id: &str) -> Option<HeldMove> {
        self.held_moves.borrow().get(task_id).cloned()
    }

    pub fn set_held_move(&self, task_id: &str, held: HeldMove) {
        self.held_moves
            .borrow_mut()
            .insert(task_id.to_owned(), held);
    }

    pub fn clear_held_move(&self, task_id: &str) {
        self.held_moves.borrow_mut().shift_remove(task_id);
    }

    /// Who hears the id of each task whose recovery is forgotten.
    pub fn set_forget_listener(&self, listener: Option<ForgetListener>) {
        *self.forget_listener.borrow_mut() = listener;
    }

    #[must_use]
    pub fn entry(&self, task_id: &str) -> Option<SharedRecovery> {
        self.entries.borrow().get(task_id).cloned()
    }

    /// Keeps the entry under its task, in place of the one that was there.
    pub fn set_entry(&self, entry: SharedRecovery) {
        let task_id = entry.borrow().task_id.clone();
        self.entries.borrow_mut().insert(task_id, entry);
    }

    /// The first entry of the session.
    #[must_use]
    pub fn entry_for_session(&self, session_id: &str) -> Option<SharedRecovery> {
        let entries = self.entries.borrow();
        entries
            .values()
            .find(|entry| entry.borrow().session_id == session_id)
            .cloned()
    }

    /// Whether an attempt waits for its time, or runs.
    #[must_use]
    pub fn is_under_recovery(&self, task_id: &str) -> bool {
        self.entry(task_id).is_some_and(|entry| {
            let entry = entry.borrow();
            entry.timer.is_some() || entry.in_flight
        })
    }

    pub fn forget(&self, task_id: &str) {
        self.clear_held_move(task_id);
        let Some(entry) = self.entries.borrow_mut().shift_remove(task_id) else {
            return;
        };
        if let Some(timer) = entry.borrow_mut().timer.take() {
            self.timers.clear(timer);
        }
        let listener = self.forget_listener.borrow().clone();
        if let Some(listener) = listener {
            listener(task_id);
        }
    }

    /// Forgets every task of the workflow.
    pub fn cancel_workflow(&self, workflow_id: &str) {
        let of_workflow: Vec<String> = self
            .entries
            .borrow()
            .iter()
            .filter(|(_, entry)| entry.borrow().workflow_id == workflow_id)
            .map(|(task_id, _)| task_id.clone())
            .collect();
        for task_id in of_workflow {
            self.forget(&task_id);
        }
    }
}
