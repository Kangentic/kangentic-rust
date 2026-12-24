//! A clock the test turns, and work that runs when the test says so.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, poll_fn};
use kangentic_shared_types::ActivityState;
use kangentic_ui_helpers_board::page::{Clock, Spawn};

/// The one of `src/shared/activity-engine/activity-state.ts`, which another task ports.
pub fn requires_user_interaction(state: Option<ActivityState>) -> bool {
    matches!(state, Some(ActivityState::Idle | ActivityState::Permission))
}

#[derive(Default)]
pub struct FakeClock(pub Cell<i64>);

impl Clock for FakeClock {
    fn now(&self) -> i64 {
        self.0.get()
    }
}

/// Work nobody waits for.
#[derive(Default)]
pub struct Background(RefCell<Vec<LocalBoxFuture<'static, ()>>>);

impl Spawn for Background {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.0.borrow_mut().push(work);
    }
}

impl Background {
    /// Runs everything as far as it goes.
    pub fn run(&self) {
        for mut work in self.0.take() {
            let mut context = Context::from_waker(Waker::noop());
            if work.poll_unpin(&mut context).is_pending() {
                self.0.borrow_mut().push(work);
            }
        }
    }
}

type Slot<Answer> = Rc<RefCell<Option<Answer>>>;

/// Requests the test answers, in the order they were made.
pub struct Requests<Answer>(RefCell<VecDeque<Slot<Answer>>>);

impl<Answer> Default for Requests<Answer> {
    fn default() -> Self {
        Self(RefCell::default())
    }
}

impl<Answer: 'static> Requests<Answer> {
    pub fn ask(&self) -> LocalBoxFuture<'static, Answer> {
        let slot = Slot::default();
        self.0.borrow_mut().push_back(Rc::clone(&slot));
        poll_fn(move |_| slot.borrow_mut().take().map_or(Poll::Pending, Poll::Ready)).boxed_local()
    }

    pub fn count(&self) -> usize {
        self.0.borrow().len()
    }

    /// Answers one request. The first answer counts.
    pub fn answer(&self, index: usize, answer: Answer) {
        if let Some(slot) = self.0.borrow().get(index) {
            slot.borrow_mut().get_or_insert(answer);
        }
    }

    pub fn forget_first(&self) {
        self.0.borrow_mut().pop_front();
    }
}
