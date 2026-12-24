//! A page whose clock moves only when a test says so.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::task::{Context, Waker};

use futures_util::future::LocalBoxFuture;
use kangentic_ui_helpers_text::open::{TimedToastInput, Toasts};
use kangentic_ui_helpers_text::page::{Spawn, TimerId, Timers};
use kangentic_ui_helpers_text::tooltip::CloseTip;
use serde_json::Value;

struct Timer {
    id: TimerId,
    at: f64,
    run: Box<dyn FnOnce()>,
}

/// The timers of `withClock` in `fixtures/record/page.ts`.
pub struct FakeTimers {
    now: Cell<f64>,
    last_id: Cell<TimerId>,
    waiting: RefCell<Vec<Timer>>,
}

impl FakeTimers {
    pub fn new() -> Rc<Self> {
        Rc::new(Self {
            now: Cell::new(1000.0),
            last_id: Cell::new(0),
            waiting: RefCell::default(),
        })
    }

    /// Runs every timer that is due in the next `ms` milliseconds, in order.
    pub fn advance(&self, ms: f64) {
        let end = self.now.get() + ms;
        loop {
            let due = {
                let mut waiting = self.waiting.borrow_mut();
                waiting.sort_by(|left, right| left.at.total_cmp(&right.at).then(left.id.cmp(&right.id)));
                let is_due = waiting.first().is_some_and(|timer| timer.at <= end);
                is_due.then(|| waiting.remove(0))
            };
            let Some(timer) = due else {
                break;
            };
            self.now.set(self.now.get().max(timer.at));
            (timer.run)();
        }
        self.now.set(end);
    }
}

impl Timers for FakeTimers {
    fn now(&self) -> f64 {
        self.now.get()
    }

    fn set_timeout(&self, delay_ms: f64, run: Box<dyn FnOnce()>) -> TimerId {
        let id = self.last_id.get() + 1;
        self.last_id.set(id);
        let at = self.now.get() + delay_ms;
        self.waiting.borrow_mut().push(Timer { id, at, run });
        id
    }

    fn clear_timeout(&self, timer: TimerId) {
        self.waiting.borrow_mut().retain(|waiting| waiting.id != timer);
    }
}

/// Work that runs when a test says so.
#[derive(Default)]
pub struct FakeSpawn(RefCell<Vec<LocalBoxFuture<'static, ()>>>);

impl FakeSpawn {
    /// Lets all work go on as far as it can.
    pub fn run(&self) {
        let mut work = self.0.take();
        work.retain_mut(|work| {
            work.as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        });
        self.0.borrow_mut().extend(work);
    }
}

impl Spawn for FakeSpawn {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.0.borrow_mut().push(work);
    }
}

/// Keeps every toast, as the store does: one that main did not report has no such field.
#[derive(Default)]
pub struct KeptToasts(pub RefCell<Vec<TimedToastInput>>);

impl Toasts for KeptToasts {
    fn add_toast(&self, mut toast: TimedToastInput) {
        toast.reported = toast.reported.filter(|reported| *reported);
        self.0.borrow_mut().push(toast);
    }
}

type WeakClose = Weak<dyn Fn()>;

/// A tip's close function that is handed itself, to let go of its place.
pub fn close_tip(run: impl Fn(&CloseTip) + 'static) -> CloseTip {
    let itself: Rc<RefCell<Option<WeakClose>>> = Rc::default();
    let own = Rc::clone(&itself);
    let close: CloseTip = Rc::new(move || {
        let close = own.borrow().as_ref().and_then(Weak::upgrade).unwrap();
        run(&close);
    });
    *itself.borrow_mut() = Some(Rc::downgrade(&close));
    close
}

/// The parts of a recorded step: its name, then its values.
pub fn step_name(step: &Value) -> &str {
    step[0].as_str().unwrap()
}

/// Lines a fake writes down, taken after each step.
#[derive(Clone, Default)]
pub struct Log(Rc<RefCell<Vec<String>>>);

impl Log {
    pub fn add(&self, line: impl Into<String>) {
        self.0.borrow_mut().push(line.into());
    }

    pub fn take(&self) -> Vec<String> {
        self.0.take()
    }
}
