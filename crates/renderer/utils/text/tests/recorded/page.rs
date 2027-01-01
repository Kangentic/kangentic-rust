//! A page whose clock moves only when a test says so.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::task::{Context, Waker};

use futures_util::future::LocalBoxFuture;
use kangentic_ui_utils_board::open::{PersistentToastInput, TimedToastInput, Toasts};
use kangentic_ui_utils_board::page::{Clock, Spawn};
use kangentic_ui_utils_board::renderer_failure::RendererFailures;
use kangentic_ui_utils_board::terminal::terminal_grid_registry::TerminalTrace;
use kangentic_ui_utils_text::look::tooltip::CloseTip;
use kangentic_ui_utils_text::page::{Frames, Microtasks, TimerId, Timers};
use kangentic_ui_utils_text::registration::Registration;
use serde_json::{Value, json};
use tracing::field::{Field, Visit};
use tracing::{Event, Metadata, Subscriber, span};

struct Timer {
    id: TimerId,
    at: f64,
    run: Box<dyn FnOnce()>,
}

type FrameCallback = Box<dyn FnOnce(f64)>;

/// The timers of `withClock` in `fixtures/record/page.ts`.
pub struct FakeTimers {
    now: Cell<f64>,
    last_id: Cell<TimerId>,
    waiting: RefCell<Vec<Timer>>,
    frames: RefCell<Vec<FrameCallback>>,
}

impl FakeTimers {
    pub fn new() -> Rc<Self> {
        Rc::new(Self {
            now: Cell::new(1000.0),
            last_id: Cell::new(0),
            waiting: RefCell::default(),
            frames: RefCell::default(),
        })
    }

    /// Draws a frame now.
    pub fn draw_frame(&self) {
        for run in self.frames.take() {
            run(self.now.get());
        }
    }

    /// Runs every timer that is due in the next `ms` milliseconds, in order.
    pub fn advance(&self, ms: f64) {
        let end = self.now.get() + ms;
        loop {
            let due = {
                let mut waiting = self.waiting.borrow_mut();
                waiting.sort_by(|left, right| {
                    left.at.total_cmp(&right.at).then(left.id.cmp(&right.id))
                });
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
        self.waiting
            .borrow_mut()
            .retain(|waiting| waiting.id != timer);
    }
}

impl Frames for FakeTimers {
    fn request_frame(&self, run: FrameCallback) {
        self.frames.borrow_mut().push(run);
    }
}

/// Work that runs when a test says so, once the code that asked for it is done.
#[derive(Default)]
pub struct FakeMicrotasks(RefCell<Vec<Box<dyn FnOnce()>>>);

impl FakeMicrotasks {
    pub fn run(&self) {
        loop {
            let waiting = self.0.take();
            if waiting.is_empty() {
                return;
            }
            waiting.into_iter().for_each(|run| run());
        }
    }
}

impl Microtasks for FakeMicrotasks {
    fn queue_microtask(&self, run: Box<dyn FnOnce()>) {
        self.0.borrow_mut().push(run);
    }
}

/// The trace of a packaged app, which keeps nothing.
pub fn no_trace() -> Rc<TerminalTrace> {
    Rc::new(TerminalTrace::new(false, Rc::new(FakeClock::default())))
}

/// The time of day, which a test sets.
#[derive(Default)]
pub struct FakeClock(pub Cell<i64>);

impl Clock for FakeClock {
    fn now(&self) -> i64 {
        self.0.get()
    }
}

/// Error reporting that writes each report to the log.
pub fn logged_failures(log: &Log) -> Rc<RendererFailures> {
    let failures = RendererFailures::new(String::new);
    let log = log.clone();
    failures.set_sink(Some(Rc::new(move |failure| {
        let (tags, contexts) = (
            failure.tags,
            serde_json::to_string(&failure.contexts).unwrap(),
        );
        log.add(format!(
            "report {} {} {} {contexts}",
            tags.area, tags.op, tags.error_name
        ));
    })));
    Rc::new(failures)
}

thread_local! {
    /// Where this thread's log lines go. A subscriber has to be `Sync`, which a `Log` is not.
    static LINES: RefCell<Log> = RefCell::default();
}

/// Runs `body` with every line of the app's log written to `log`, in its place among the others.
pub fn with_logged_lines<Answer>(log: &Log, body: impl FnOnce() -> Answer) -> Answer {
    struct Lines;
    struct Message<'a>(&'a mut String);
    impl Visit for Message<'_> {
        fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
            if field.name() == "message" {
                *self.0 = format!("{value:?}");
            }
        }
    }
    impl Subscriber for Lines {
        fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _span: &span::Attributes<'_>) -> span::Id {
            span::Id::from_u64(1)
        }
        fn record(&self, _span: &span::Id, _values: &span::Record<'_>) {}
        fn record_follows_from(&self, _span: &span::Id, _follows: &span::Id) {}
        fn event(&self, event: &Event<'_>) {
            let mut line = String::new();
            event.record(&mut Message(&mut line));
            LINES.with_borrow(|log| log.add(line));
        }
        fn enter(&self, _span: &span::Id) {}
        fn exit(&self, _span: &span::Id) {}
    }
    LINES.set(log.clone());
    kangentic_port_fixtures::keep_every_line();
    tracing::subscriber::with_default(Lines, body)
}

/// Drops the registration at the place a step names, if it is still there.
pub fn leave(list: &mut [Option<Registration>], step: &Value) {
    let index = usize::try_from(step[1].as_u64().unwrap()).unwrap();
    drop(list.get_mut(index).and_then(Option::take));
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

    fn add_persistent_toast(&self, _toast: PersistentToastInput) -> String {
        unreachable!("nothing here raises one")
    }

    fn dismiss_toast(&self, _id: &str) {
        unreachable!("nothing here takes one down")
    }

    fn is_toast_shown(&self, _id: &str) -> bool {
        unreachable!("nothing here asks")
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

pub fn number(value: &Value) -> f64 {
    value.as_f64().unwrap()
}

pub fn index(value: &Value) -> usize {
    usize::try_from(value.as_u64().unwrap()).unwrap()
}

pub fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

pub fn texts(value: &Value) -> Vec<&str> {
    value.as_array().unwrap().iter().map(text).collect()
}

/// Answers each step with what `run` says and what was written down during it.
pub fn drive(steps: &[Value], log: &Log, mut run: impl FnMut(&Value) -> Value) -> Vec<Value> {
    let mut answer = |step| {
        let state = run(step);
        json!({ "log": log.take(), "state": state })
    };
    steps.iter().map(&mut answer).collect()
}
