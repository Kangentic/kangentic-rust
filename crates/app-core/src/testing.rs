//! What the tests of this crate share.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use futures_util::stream::FuturesUnordered;
use futures_util::{FutureExt as _, StreamExt as _};
use kangentic_activity_tracking::{Clock, Timers};
use kangentic_pty_lifecycle::main_thread::Tasks;

/// A clock that moves when the test says so.
pub struct ManualClock {
    start_ms: i64,
    passed_ms: Cell<u64>,
}

impl ManualClock {
    pub fn at(start_ms: i64) -> Rc<Self> {
        Rc::new(Self {
            start_ms,
            passed_ms: Cell::new(0),
        })
    }

    pub fn now(&self) -> i64 {
        self.start_ms + i64::try_from(self.passed_ms.get()).unwrap()
    }

    /// Lets time pass, and runs each timer at its own moment.
    pub fn pass(&self, timers: &Timers, time_ms: u64) {
        let end = self.passed_ms.get() + time_ms;
        while let Some(next) = timers.next_deadline() {
            let next = u64::try_from(next.as_millis()).unwrap();
            if next > end {
                break;
            }
            self.passed_ms.set(next.max(self.passed_ms.get()));
            timers.run_due();
        }
        self.passed_ms.set(end);
    }
}

impl Clock for ManualClock {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a time of today is far below the limit"
    )]
    fn now_ms(&self) -> f64 {
        self.now() as f64
    }

    fn elapsed(&self) -> Duration {
        Duration::from_millis(self.passed_ms.get())
    }
}

/// Runs each task to its end when it is spawned. A task that would wait fails the test.
pub struct NowTasks;

impl Tasks for NowTasks {
    fn spawn(&self, task: LocalBoxFuture<'static, ()>) {
        task.now_or_never().expect("the task waits for something");
    }

    fn off_main(&self, work: Box<dyn FnOnce() + Send>) {
        work();
    }
}

/// Keeps each task until the test runs them all as far as they go.
#[derive(Default)]
pub struct QueuedTasks {
    new: RefCell<Vec<LocalBoxFuture<'static, ()>>>,
    waiting: RefCell<FuturesUnordered<LocalBoxFuture<'static, ()>>>,
}

impl QueuedTasks {
    pub fn run(&self) {
        let mut waiting = self.waiting.borrow_mut();
        loop {
            waiting.extend(self.new.take());
            let went_on = waiting.next().now_or_never().flatten().is_some();
            if !went_on && self.new.borrow().is_empty() {
                break;
            }
        }
    }
}

impl Tasks for QueuedTasks {
    fn spawn(&self, task: LocalBoxFuture<'static, ()>) {
        self.new.borrow_mut().push(task);
    }

    fn off_main(&self, work: Box<dyn FnOnce() + Send>) {
        work();
    }
}
