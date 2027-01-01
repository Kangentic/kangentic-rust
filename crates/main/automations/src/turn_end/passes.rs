//! `turn-end/turn-end-passes.ts`: what is under way for a task after its agent's turn, so that a move can stop it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use super::AbandonedTurns;
use crate::held_messages::move_message_outcome::MoveMessageOutcome;
use crate::runner::abort::{AbortController, AbortReason, AbortSignal};

const FOLLOW_UP_SUPERSEDED: &str = "move-follow-up:superseded";
const FOLLOW_UP_HANDED_TO_RECOVERY: &str = "move-follow-up:handed-to-recovery";

/// Hears what became of the message that followed a move.
pub type OnMoveMessage = Rc<dyn Fn(&MoveMessageOutcome)>;

/// Makes workflow recovery forget a task.
pub type ForgetRecovery = Rc<dyn Fn(&str)>;

/// A message that follows a moved task, taken from the work that was going to send it.
#[derive(Clone)]
pub struct MoveFollowUp {
    pub message: String,
    pub report: OnMoveMessage,
}

impl fmt::Debug for MoveFollowUp {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MoveFollowUp")
            .finish_non_exhaustive()
    }
}

struct TrackedFollowUp {
    follow_up: MoveFollowUp,
    controller: AbortController,
    is_sending: Rc<Cell<bool>>,
}

/// Whether workflow recovery took the message, which is why the work that had it was stopped.
#[must_use]
pub fn is_handed_to_recovery(signal: &AbortSignal) -> bool {
    signal.reason() == Some(AbortReason::Text(FOLLOW_UP_HANDED_TO_RECOVERY.into()))
}

/// Takes the work out again when it is dropped: the original's `release()`.
#[must_use = "the work counts as over when it is dropped"]
pub struct Tracked(Option<Box<dyn FnOnce()>>);

impl Drop for Tracked {
    fn drop(&mut self) {
        if let Some(release) = self.0.take() {
            release();
        }
    }
}

impl fmt::Debug for Tracked {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Tracked").finish_non_exhaustive()
    }
}

/// The work of every task.
#[derive(Default)]
pub struct TurnEndPasses {
    groups: RefCell<HashMap<String, AbortController>>,
    follow_ups: RefCell<HashMap<String, TrackedFollowUp>>,
    deliveries: RefCell<HashMap<String, Vec<AbortController>>>,
    abandoned: Rc<AbandonedTurns>,
    forget_recovery: RefCell<Option<ForgetRecovery>>,
}

impl TurnEndPasses {
    #[must_use]
    pub fn new(abandoned: Rc<AbandonedTurns>) -> Rc<Self> {
        Rc::new(Self {
            abandoned,
            ..Self::default()
        })
    }

    /// Connects `forgetWorkflowRecovery`. The workflows need these passes first.
    pub fn set_forget_recovery(&self, forget: ForgetRecovery) {
        *self.forget_recovery.borrow_mut() = Some(forget);
    }

    /// `trackTurnEndGroup`
    pub fn track_group(self: &Rc<Self>, task_id: &str, controller: &AbortController) -> Tracked {
        let key = task_id.to_owned();
        self.groups
            .borrow_mut()
            .insert(key.clone(), controller.clone());
        let (passes, controller) = (self.clone(), controller.clone());
        Tracked(Some(Box::new(move || {
            let mut groups = passes.groups.borrow_mut();
            if groups
                .get(&key)
                .is_some_and(|current| current.is(&controller))
            {
                groups.remove(&key);
            }
        })))
    }

    /// `hasTurnEndGroup`
    #[must_use]
    pub fn has_group(&self, task_id: &str) -> bool {
        self.groups.borrow().contains_key(task_id)
    }

    /// `hasMoveFollowUp`
    #[must_use]
    pub fn has_follow_up(&self, task_id: &str) -> bool {
        self.follow_ups.borrow().contains_key(task_id)
    }

    fn abort_follow_up(&self, task_id: &str) {
        let follow_ups = self.follow_ups.borrow();
        let controller = follow_ups
            .get(task_id)
            .map(|tracked| tracked.controller.clone());
        drop(follow_ups);
        if let Some(controller) = controller {
            controller.abort_with(FOLLOW_UP_SUPERSEDED);
        }
    }

    /// `trackTurnEndFollowUp`. An earlier one of the task is stopped.
    pub fn track_follow_up(
        self: &Rc<Self>,
        task_id: &str,
        controller: &AbortController,
        follow_up: MoveFollowUp,
    ) -> Tracked {
        self.abort_follow_up(task_id);
        let key = task_id.to_owned();
        let tracked = TrackedFollowUp {
            follow_up,
            controller: controller.clone(),
            is_sending: Rc::default(),
        };
        let replaced = self.follow_ups.borrow_mut().insert(key.clone(), tracked);
        drop(replaced);
        let (passes, controller) = (self.clone(), controller.clone());
        Tracked(Some(Box::new(move || {
            let mut follow_ups = passes.follow_ups.borrow_mut();
            let current = follow_ups.get(&key);
            let released = if current.is_some_and(|current| current.controller.is(&controller)) {
                follow_ups.remove(&key)
            } else {
                None
            };
            drop(follow_ups);
            drop(released);
        })))
    }

    /// `markMoveFollowUpSending`: from here on, recovery cannot take the message.
    pub fn mark_follow_up_sending(&self, task_id: &str, controller: &AbortController) {
        let follow_ups = self.follow_ups.borrow();
        if let Some(tracked) = follow_ups
            .get(task_id)
            .filter(|tracked| tracked.controller.is(controller))
        {
            tracked.is_sending.set(true);
        }
    }

    /// `takeMoveFollowUpMessage`, for workflow recovery. The work that had it is stopped.
    #[must_use]
    pub fn take_follow_up(&self, task_id: &str) -> Option<MoveFollowUp> {
        let mut follow_ups = self.follow_ups.borrow_mut();
        if follow_ups.get(task_id)?.is_sending.get() {
            return None;
        }
        let tracked = follow_ups.remove(task_id)?;
        drop(follow_ups);
        tracked.controller.abort_with(FOLLOW_UP_HANDED_TO_RECOVERY);
        Some(tracked.follow_up)
    }

    /// `supersedeTurnEndWork`: the task moves. `except_own_group` is for a move that its group makes.
    pub fn supersede(&self, task_id: &str, except_own_group: bool) {
        if !except_own_group {
            let group = self.groups.borrow().get(task_id).cloned();
            if let Some(group) = group {
                group.abort();
            }
        }
        self.abort_follow_up(task_id);
        self.abandoned.forget_task(task_id);
        let forget = self.forget_recovery.borrow().clone();
        if let Some(forget) = forget {
            forget(task_id);
        }
    }

    /// `trackMessageDelivery`
    pub fn track_delivery(self: &Rc<Self>, task_id: &str, controller: &AbortController) -> Tracked {
        let key = task_id.to_owned();
        let mut deliveries = self.deliveries.borrow_mut();
        deliveries
            .entry(key.clone())
            .or_default()
            .push(controller.clone());
        drop(deliveries);
        let (passes, controller) = (self.clone(), controller.clone());
        Tracked(Some(Box::new(move || {
            let mut deliveries = passes.deliveries.borrow_mut();
            let Some(current) = deliveries.get_mut(&key) else {
                return;
            };
            current.retain(|other| !other.is(&controller));
            if current.is_empty() {
                deliveries.remove(&key);
            }
        })))
    }

    /// `supersedeMessageDeliveries`
    pub fn supersede_deliveries(&self, task_id: &str) {
        let deliveries = self.deliveries.borrow_mut().remove(task_id);
        for controller in deliveries.unwrap_or_default() {
            controller.abort();
        }
    }

    /// `hasPendingMessageDelivery`
    #[must_use]
    pub fn has_delivery(&self, task_id: &str) -> bool {
        self.deliveries.borrow().contains_key(task_id)
    }
}

impl fmt::Debug for TurnEndPasses {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TurnEndPasses")
            .finish_non_exhaustive()
    }
}
