//! Plays recorded steps on the port. `play` in `ui-hooks/fixtures/record/page.ts` says what each one does.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};

use dioxus::core::NoOpMutations;
use dioxus::prelude::VirtualDom;
use futures_util::future::LocalBoxFuture;
use kangentic_artifact_viewer::bridge::messages::Push;
use kangentic_artifact_viewer::bridge::messages::analytics::TrackFeatureUsed;
use kangentic_artifact_viewer::bridge::messages::browser::{
    OnDownloadDone, OnPaneCloseRequest, OnPaneOpenRequest,
};
use kangentic_artifact_viewer::bridge::messages::shell::ShowItemInFolder;
use kangentic_artifact_viewer::bridge::messages::task_detail_ownership::{
    OnCloseHere, OnOpenHere, RequestOpen, SyncOwned,
};
use kangentic_core_link::{Failure, Request};
use kangentic_ui_kit::link::{Answer, CoreLink, Following, RawUpdate};
use kangentic_ui_pop_out::app::Pushes;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_utils_text::page::{TimerId, Timers};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

pub type Step = Vec<Value>;
type Outcome = Rc<RefCell<Option<Result<Value, Failure>>>>;
type Listener = (TimerId, &'static str, Rc<dyn Fn(Value)>);

struct Timer {
    id: TimerId,
    at: f64,
    run: Box<dyn FnOnce()>,
}

/// What each message is called in the original, and its parameters in their order.
const CALLS: [(&str, &str, &[&str]); 4] = [
    (
        RequestOpen::NAME,
        "taskDetailOwnership.requestOpen",
        &["projectId", "taskId", "host"],
    ),
    (
        SyncOwned::NAME,
        "taskDetailOwnership.syncOwned",
        &["host", "entries"],
    ),
    (
        TrackFeatureUsed::NAME,
        "analytics.trackFeatureUsed",
        &["feature"],
    ),
    (
        ShowItemInFolder::NAME,
        "shell.showItemInFolder",
        &["fullPath"],
    ),
];
const PUSHES: [(&str, &str, &[&str]); 5] = [
    (
        OnOpenHere::METHOD,
        OnOpenHere::CHANNEL,
        &["projectId", "taskId", "host"],
    ),
    (
        OnCloseHere::METHOD,
        OnCloseHere::CHANNEL,
        &["projectId", "taskId", "host"],
    ),
    (
        OnPaneOpenRequest::METHOD,
        OnPaneOpenRequest::CHANNEL,
        &["projectId", "taskId", "purpose"],
    ),
    (
        OnPaneCloseRequest::METHOD,
        OnPaneCloseRequest::CHANNEL,
        &["projectId", "taskIds"],
    ),
    (
        OnDownloadDone::METHOD,
        OnDownloadDone::CHANNEL,
        &["download"],
    ),
];

/// The value with sorted keys.
pub fn plain(value: Value) -> Value {
    match value {
        Value::Array(items) => items.into_iter().map(plain).collect(),
        Value::Object(members) => {
            let mut members: Vec<(String, Value)> = members.into_iter().collect();
            members.sort_by(|(left, _), (right, _)| left.cmp(right));
            let members = members
                .into_iter()
                .map(|(key, member)| (key, plain(member)));
            members.collect::<Map<_, _>>().into()
        }
        other => other,
    }
}

/// The value a step has at this place. One that is not there is `null`.
pub fn read<T: DeserializeOwned>(values: &[Value], index: usize) -> T {
    let value = values.get(index).cloned().unwrap_or_default();
    serde_json::from_value(value).unwrap_or_else(|error| panic!("{index} of {values:?}: {error}"))
}

struct Awake;
impl Wake for Awake {
    fn wake(self: Arc<Self>) {}
}

/// The page and the main process of a scene. Nothing in it moves by itself.
#[derive(Default)]
pub struct Scene {
    lines: RefCell<Vec<Value>>,
    now: Cell<f64>,
    last_id: Cell<TimerId>,
    timers: RefCell<Vec<Timer>>,
    work: RefCell<Vec<LocalBoxFuture<'static, ()>>>,
    calls: RefCell<Vec<(String, Outcome)>>,
    pushes: Rc<RefCell<Vec<Listener>>>,
    /// What is on the page.
    pub dom: RefCell<Option<VirtualDom>>,
}

impl Scene {
    pub fn note(&self, line: Value) {
        self.lines.borrow_mut().push(plain(line));
    }

    pub fn work_on(&self, work: LocalBoxFuture<'static, ()>) {
        self.work.borrow_mut().push(work);
    }

    fn id(&self) -> TimerId {
        self.last_id.set(self.last_id.get() + 1);
        self.last_id.get()
    }

    /// Sends a message to the main process, which answers when a step says so.
    pub fn call(&self, method: &str, arguments: Vec<Value>) -> Answer {
        let line = [json!("call"), json!(method)].into_iter().chain(arguments);
        self.note(line.collect());
        let outcome = Outcome::default();
        self.calls
            .borrow_mut()
            .push((method.to_owned(), Rc::clone(&outcome)));
        Box::pin(std::future::poll_fn(move |_| {
            outcome.take().map_or(Poll::Pending, Poll::Ready)
        }))
    }

    fn settle_call(&self, method: &str, outcome: Result<Value, Failure>) {
        let mut calls = self.calls.borrow_mut();
        let place = calls.iter().position(|(waits, _)| waits == method);
        let (_, waits) = calls.remove(place.expect("a call that waits"));
        waits.replace(Some(outcome));
    }

    /// Sends what the main process sends, to who hears it.
    pub fn push(&self, method: &str, values: &[Value]) {
        let push = PUSHES.iter().find(|(name, ..)| *name == method);
        let (_, channel, names) = push.expect("a known push");
        let names = names.iter().map(|name| (*name).to_owned());
        let push: Map<String, Value> = names.zip(values.iter().cloned()).collect();
        let listeners = self.pushes.borrow().clone();
        for (_, _, hear) in listeners.iter().filter(|(_, hears, _)| hears == channel) {
            hear(push.clone().into());
        }
    }

    /// Lets everything go on that can.
    fn settle(&self) {
        let waker = Waker::from(Arc::new(Awake));
        for _ in 0..6 {
            let mut work = self.work.take();
            work.retain_mut(|work| {
                work.as_mut()
                    .poll(&mut Context::from_waker(&waker))
                    .is_pending()
            });
            self.work.borrow_mut().extend(work);
            if let Some(dom) = self.dom.borrow_mut().as_mut() {
                dom.process_events();
                dom.render_immediate(&mut NoOpMutations);
            }
        }
    }

    fn wait(&self, milliseconds: f64) {
        let end = self.now.get() + milliseconds;
        loop {
            let due = {
                let mut timers = self.timers.borrow_mut();
                timers.sort_by(|left, right| {
                    left.at.total_cmp(&right.at).then(left.id.cmp(&right.id))
                });
                let is_due = timers.first().is_some_and(|timer| timer.at <= end);
                is_due.then(|| timers.remove(0))
            };
            let Some(timer) = due else {
                break;
            };
            self.now.set(timer.at);
            (timer.run)();
            self.settle();
        }
        self.now.set(end);
    }

    /// Gives the lines written down in each step. `act` does the steps the scene has of its own.
    pub fn play(&self, steps: &[Step], act: impl Fn(&str, &[Value])) -> Vec<Vec<Value>> {
        let play = |step: &Step| {
            let (name, values) = step.split_first().expect("a step starts with its name");
            match name.as_str().expect("a name") {
                "wait" => self.wait(read(values, 0)),
                "answer" => self.settle_call(&read::<String>(values, 0), Ok(values[1].clone())),
                "fail" => {
                    let failure = Failure::new("Error", read::<String>(values, 1));
                    self.settle_call(&read::<String>(values, 0), Err(failure));
                }
                name => act(name, values),
            }
            self.settle();
            self.lines.take()
        };
        steps.iter().map(play).collect()
    }
}

impl Timers for Scene {
    fn now(&self) -> f64 {
        self.now.get()
    }

    fn set_timeout(&self, delay_ms: f64, run: Box<dyn FnOnce()>) -> TimerId {
        let (id, at) = (self.id(), self.now.get() + delay_ms);
        self.timers.borrow_mut().push(Timer { id, at, run });
        id
    }

    fn clear_timeout(&self, timer: TimerId) {
        self.timers
            .borrow_mut()
            .retain(|waiting| waiting.id != timer);
    }
}

impl Pushes for Scene {
    fn hear(&self, channel: &'static str, listener: Box<dyn Fn(Value)>) -> Subscription {
        let (id, pushes) = (self.id(), Rc::clone(&self.pushes));
        pushes.borrow_mut().push((id, channel, listener.into()));
        Subscription::new(move || pushes.borrow_mut().retain(|(known, ..)| *known != id))
    }
}

/// The way to the main process.
pub struct SceneLink(pub Rc<Scene>);

impl CoreLink for SceneLink {
    fn request(&self, name: &'static str, params: Value) -> Answer {
        let call = CALLS.iter().find(|(channel, ..)| *channel == name);
        let (_, method, names) = call.expect("a known message");
        let arguments = names.iter().map(|name| params[*name].clone()).collect();
        self.0.call(method, arguments)
    }

    fn follow(&self, topic: &'static str, _hear: Box<dyn FnMut(RawUpdate)>) -> Following {
        panic!("no window follows {topic}")
    }
}
