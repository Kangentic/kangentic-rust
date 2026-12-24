//! The window a scenario runs in. It writes down every call, and answers when the scenario says so.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use futures_util::future::{LocalBoxFuture, poll_fn};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_content::error_reporting::ipc_rejection::is_ipc_rejection_main_saw;
use kangentic_ui_stores::window::{Answer, FailureText, OpenProject, Toast, Window};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::play::plain;

type Settled = Rc<RefCell<Option<Result<Value, String>>>>;

struct Timer {
    due: i64,
    ring: Box<dyn FnOnce()>,
}

pub struct FakeWindow {
    pub log: RefCell<Vec<Value>>,
    replies: Value,
    waiting: RefCell<Vec<(String, Settled)>>,
    work: RefCell<Vec<LocalBoxFuture<'static, ()>>>,
    timers: RefCell<BTreeMap<u64, Timer>>,
    now: Cell<i64>,
}

impl FakeWindow {
    pub fn new(replies: Value) -> Self {
        Self {
            log: RefCell::default(),
            replies,
            waiting: RefCell::default(),
            work: RefCell::default(),
            timers: RefCell::default(),
            // 2026-05-01T08:00:00.000Z, the time every scenario starts at.
            now: Cell::new(1_777_622_400_000),
        }
    }

    pub fn call<T: DeserializeOwned + 'static>(&self, name: &str, mut arguments: Vec<Value>) -> Answer<T> {
        while arguments.last().is_some_and(Value::is_null) {
            arguments.pop();
        }
        let mut entry = vec![json!("call"), json!(name)];
        entry.extend(arguments.into_iter().map(plain));
        self.log.borrow_mut().push(entry.into());
        let settled = Settled::default();
        if let Some(reply) = self.replies.get(name) {
            settled.replace(Some(Ok(reply.clone())));
        } else {
            self.waiting
                .borrow_mut()
                .push((name.to_owned(), Rc::clone(&settled)));
        }
        let name = name.to_owned();
        let mut asked = false;
        Box::pin(poll_fn(move |_| {
            // A promise that is settled already is still not read before the code after the call.
            if !std::mem::replace(&mut asked, true) {
                return Poll::Pending;
            }
            match settled.borrow_mut().take() {
                None => Poll::Pending,
                Some(Ok(value)) => Poll::Ready(Ok(serde_json::from_value(value)
                    .unwrap_or_else(|error| panic!("the answer to {name}: {error}")))),
                Some(Err(message)) => Poll::Ready(Err(CaughtError {
                    name: Some("Error".to_owned()),
                    message,
                    ..CaughtError::default()
                })),
            }
        }))
    }

    /// Answers one of the calls of this name that wait. `nth` counts from the oldest, or from the newest
    /// when it is below zero.
    pub fn settle_call(&self, name: &str, nth: i64, outcome: Result<Value, String>) {
        let mut waiting = self.waiting.borrow_mut();
        let places: Vec<usize> = waiting
            .iter()
            .enumerate()
            .filter(|(_, (waits, _))| waits == name)
            .map(|(place, _)| place)
            .collect();
        let index = usize::try_from(nth).unwrap_or_else(|_| places.len() - usize::try_from(-nth).unwrap());
        let place = *places
            .get(index)
            .unwrap_or_else(|| panic!("nothing waits for {name}"));
        let (_, settled) = waiting.remove(place);
        settled.replace(Some(outcome));
    }

    /// Lets all work that can go on, go on.
    pub fn run(&self) {
        let mut context = Context::from_waker(Waker::noop());
        for _ in 0..30 {
            let work = std::mem::take(&mut *self.work.borrow_mut());
            let unfinished: Vec<_> = work
                .into_iter()
                .filter_map(|mut work| work.as_mut().poll(&mut context).is_pending().then_some(work))
                .collect();
            self.work.borrow_mut().splice(0..0, unfinished);
        }
    }

    pub fn wait(&self, milliseconds: i64) {
        let until = self.now.get() + milliseconds;
        loop {
            let due = self
                .timers
                .borrow()
                .iter()
                .filter(|(_, timer)| timer.due <= until)
                .min_by_key(|(id, timer)| (timer.due, **id))
                .map(|(id, _)| *id);
            let Some(id) = due else { break };
            let timer = self.timers.borrow_mut().remove(&id).unwrap();
            self.now.set(timer.due);
            (timer.ring)();
        }
        self.now.set(until);
    }
}

impl Window for FakeWindow {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.work.borrow_mut().push(work);
    }

    fn now(&self) -> i64 {
        self.now.get()
    }

    fn current_project(&self) -> Option<OpenProject> {
        None
    }

    fn add_toast(&self, _toast: Toast) {}

    /// Leaves out what the original's reporter leaves out: a failure the main process saw, and a second one
    /// of the same kind.
    fn report_failure(&self, area: &'static str, operation: &'static str, error: &CaughtError) {
        let entry = json!(["report", area, operation]);
        let mut log = self.log.borrow_mut();
        if !is_ipc_rejection_main_saw(&error.message) && !log.contains(&entry) {
            log.push(entry);
        }
    }

    fn describe_error(&self, error: &CaughtError) -> String {
        error.message.clone()
    }

    fn failure_text(&self, error: &CaughtError, _reason_fallback: Option<&str>) -> FailureText {
        FailureText {
            message: error.message.clone(),
            reported: false,
        }
    }

    fn as_sentence(&self, reason: &str) -> String {
        reason.to_owned()
    }
}
