//! `held-off-stops.ts`: tasks whose stop waits because something is connected to what they left running.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_workflows::agent::agent_app::Background;

use super::parked::{ParkedStopResult, ParkedStopTarget};
use crate::runner::started::Started;

/// They are looked at again once in so many ticks.
const HELD_OFF_RECHECK_TICKS: u32 = 5;

#[derive(Default)]
pub(crate) struct HeldOffStops {
    targets: RefCell<IndexMap<String, ParkedStopTarget>>,
    ticks: Cell<u32>,
    is_checking: Cell<bool>,
}

const fn stays_held_off(result: ParkedStopResult) -> bool {
    matches!(
        result,
        ParkedStopResult::HeldOff | ParkedStopResult::Unknown | ParkedStopResult::AlreadyRunning
    )
}

impl HeldOffStops {
    pub(crate) fn add(&self, target: ParkedStopTarget) {
        self.targets
            .borrow_mut()
            .insert(target.task_id.clone(), target);
    }

    /// `onTick`. The attempts go one after the other, and never twice at once.
    pub(crate) fn on_tick(
        self: &Rc<Self>,
        background: &dyn Background,
        attempt: impl Fn(ParkedStopTarget) -> LocalBoxFuture<'static, ParkedStopResult> + 'static,
    ) {
        if self.targets.borrow().is_empty() {
            self.ticks.set(0);
            return;
        }
        self.ticks.set(self.ticks.get() + 1);
        if self.ticks.get() < HELD_OFF_RECHECK_TICKS || self.is_checking.get() {
            return;
        }
        self.ticks.set(0);
        self.is_checking.set(true);
        let stops = self.clone();
        let check = async move {
            let targets = stops.targets.borrow().clone();
            for (task_id, target) in targets {
                if !stays_held_off(attempt(target).await) {
                    stops.targets.borrow_mut().shift_remove(&task_id);
                }
            }
            stops.is_checking.set(false);
        };
        drop(Started::new(background, check));
    }
}
