//! A window that was opened as a test says, and the lines the port logs.

use std::cell::RefCell;
use std::fmt::Debug;
use std::rc::Rc;

use kangentic_artifact_viewer::bridge::window_start::WindowStart;
use kangentic_shared_types::PopOutAdoption;
use kangentic_ui_pop_out::page::{HearKey, PopOutPage};
use kangentic_ui_stores_board::Subscription;
use serde_json::{Value, json};
use tracing::field::{Field, Visit};
use tracing::{Event, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::{Context, SubscriberExt as _};

pub struct Window {
    pub start: RefCell<WindowStart>,
    hash: String,
}

impl Window {
    pub fn new(descriptor: &Value, warm_kind: Option<String>, hash: &str) -> Self {
        let mut start = WindowStart::read::<&str>(&[]);
        start.pop_out = serde_json::from_value(descriptor.clone()).unwrap();
        start.warm_kind = warm_kind;
        Self {
            start: RefCell::new(start),
            hash: hash.to_owned(),
        }
    }
}

impl PopOutPage for Window {
    fn window_start(&self) -> WindowStart {
        self.start.borrow().clone()
    }
    fn adopt(&self, adoption: &PopOutAdoption) {
        self.start.borrow_mut().adopt(adoption);
    }
    fn address_hash(&self) -> String {
        self.hash.clone()
    }
    fn set_title(&self, _: &str) {}
    fn on_key_down(&self, _: HearKey) -> Subscription {
        Subscription::new(|| {})
    }
    fn on_before_unload(&self, _: Box<dyn Fn()>) -> Subscription {
        Subscription::new(|| {})
    }
    fn has_window_in_a_layer(&self) -> bool {
        false
    }
}

pub type Log = Rc<RefCell<Vec<Value>>>;

thread_local! {
    /// Where the lines of this thread go. A layer has to be `Send`, and a log is not.
    static HEARD: RefCell<Log> = RefCell::default();
}

struct Errors;

struct Text(String);

impl Visit for Text {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        if field.name() == "message" {
            self.0 = format!("{value:?}");
        }
    }
}

impl<S: Subscriber> Layer<S> for Errors {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        if *event.metadata().level() == tracing::Level::ERROR {
            let mut text = Text(String::new());
            event.record(&mut text);
            HEARD.with_borrow(|log| log.borrow_mut().push(json!(["logs", text.0])));
        }
    }
}

/// Runs work, and writes each error it logs into `log`, as `console.error` does in a recording.
pub fn hearing_errors<Answer>(log: &Log, work: impl FnOnce() -> Answer) -> Answer {
    HEARD.set(Rc::clone(log));
    kangentic_port_fixtures::keep_every_line();
    let answer =
        tracing::subscriber::with_default(tracing_subscriber::registry().with(Errors), work);
    HEARD.take();
    answer
}
