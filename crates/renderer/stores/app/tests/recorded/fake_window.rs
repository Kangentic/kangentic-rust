//! The window a scenario runs in. It writes down every call, and answers when the scenario says so.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use futures_util::future::{LocalBoxFuture, poll_fn};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_content::error_reporting::ipc_rejection::is_ipc_rejection_main_saw;
use kangentic_ui_stores::projects::Projects;
use kangentic_ui_stores::sessions::{DetailOptions, SessionReplica};
use kangentic_ui_stores::toasts::{Callback, NewToast, Toasts};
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
    pub log: Rc<RefCell<Vec<Value>>>,
    replies: Value,
    waiting: RefCell<Vec<(String, Settled)>>,
    work: RefCell<Vec<LocalBoxFuture<'static, ()>>>,
    timers: RefCell<BTreeMap<u64, Timer>>,
    next_timer: Cell<u64>,
    now: Cell<i64>,
    pub next_id: Cell<u64>,
    /// The theme whose class the document has. Dark has none.
    pub painted: RefCell<Option<Value>>,
    /// Where the toasts of the other stores go, as in the app.
    pub toasts: RefCell<Option<Toasts>>,
    pub projects: RefCell<Option<Projects>>,
    pub sessions: RefCell<Option<SessionReplica>>,
    /// The terminals the person chose, or none.
    pub focus_claims: RefCell<Vec<Option<String>>>,
}

impl FakeWindow {
    pub fn new(replies: Value) -> Self {
        Self {
            log: Rc::default(),
            replies,
            waiting: RefCell::default(),
            work: RefCell::default(),
            timers: RefCell::default(),
            next_timer: Cell::default(),
            // 2026-05-01T08:00:00.000Z, the time every scenario starts at.
            now: Cell::new(1_777_622_400_000),
            next_id: Cell::new(0),
            painted: RefCell::default(),
            toasts: RefCell::default(),
            projects: RefCell::default(),
            sessions: RefCell::default(),
            focus_claims: RefCell::default(),
        }
    }

    /// A call whose last arguments are left out when they are `null`, as `undefined` ones are.
    pub fn call<T: DeserializeOwned + 'static>(
        &self,
        name: &str,
        mut arguments: Vec<Value>,
    ) -> Answer<T> {
        while arguments.last().is_some_and(Value::is_null) {
            arguments.pop();
        }
        self.call_with_null(name, arguments)
    }

    /// A call for which `null` as the last argument says something.
    pub fn call_with_null<T: DeserializeOwned + 'static>(
        &self,
        name: &str,
        arguments: Vec<Value>,
    ) -> Answer<T> {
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
        let index =
            usize::try_from(nth).unwrap_or_else(|_| places.len() - usize::try_from(-nth).unwrap());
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
                .filter_map(|mut work| {
                    work.as_mut()
                        .poll(&mut context)
                        .is_pending()
                        .then_some(work)
                })
                .collect();
            self.work.borrow_mut().splice(0..0, unfinished);
        }
    }

    pub fn start_timer(&self, delay_ms: u32, ring: Box<dyn FnOnce()>) -> u64 {
        let id = self.next_timer.get() + 1;
        self.next_timer.set(id);
        let due = self.now.get() + i64::from(delay_ms);
        self.timers.borrow_mut().insert(id, Timer { due, ring });
        id
    }

    pub fn stop_timer(&self, timer: u64) {
        self.timers.borrow_mut().remove(&timer);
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

/// `describeIpcError` for the errors of a scenario. The real one belongs to another crate.
fn describe(error: &CaughtError, fallback: &str) -> String {
    let text = &error.message;
    let text = text
        .strip_prefix("Error invoking remote method '")
        .and_then(|rest| Some(rest.split_once("':")?.1))
        .unwrap_or(text)
        .trim();
    let text = text.strip_prefix("Error: ").unwrap_or(text);
    if text.is_empty() { fallback } else { text }.to_owned()
}

/// `asSentence`, likewise.
fn sentence(reason: &str) -> String {
    let mut text = reason.trim().to_owned();
    if text.is_empty() {
        return "No reason was given.".to_owned();
    }
    let word = text.split([' ', ',', ':', ';']).next().unwrap_or_default();
    if word.chars().all(|character| character.is_ascii_lowercase()) {
        text[..1].make_ascii_uppercase();
    }
    if !text.ends_with(['.', '!', '?']) {
        text.push('.');
    }
    text
}

impl Window for FakeWindow {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.work.borrow_mut().push(work);
    }

    fn now(&self) -> i64 {
        self.now.get()
    }

    fn current_project(&self) -> Option<OpenProject> {
        let projects = self.projects.borrow().clone().unwrap();
        let open = projects.get().current_project.clone();
        open.map(|project| OpenProject {
            id: project.id.clone(),
            path: project.path.clone(),
        })
    }

    fn add_toast(&self, toast: Toast) {
        let toasts = self.toasts.borrow().clone().unwrap();
        let on_open = toast.opens.map(|task| {
            let sessions = self.sessions.borrow().clone().unwrap();
            let open = self.current_project().unwrap();
            Callback::new(move || {
                // `openTaskFromNotification` for a task of the open project. Another crate has it.
                assert_eq!(open.id, task.project_id);
                sessions.set(|state| state.command_bar_hide_nonce += 1);
                sessions.set_detail_task_id(Some(&task.task_id), DetailOptions::default());
            })
        });
        toasts.add_toast(NewToast {
            on_open,
            reported: toast.reported == Some(true),
            ..NewToast::timed(toast.variant, toast.title, toast.message)
        });
    }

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
        describe(error, "Unknown error")
    }

    fn failure_text(&self, error: &CaughtError, reason_fallback: Option<&str>) -> FailureText {
        FailureText {
            message: sentence(&describe(error, reason_fallback.unwrap_or("Unknown error"))),
            reported: false,
        }
    }

    fn as_sentence(&self, reason: &str) -> String {
        sentence(reason)
    }
}
