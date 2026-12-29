//! Repeats a list of calls on the port, and compares what each asked of the app around it and what came back.
//! `crates/main/automations/fixtures/record/steps.ts` has the same for the original.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::error::Error;
use std::fmt::{self, Write};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_core::project_context::ProjectContext;
use kangentic_port_fixtures::load;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use tokio::task::{LocalSet, spawn_local, yield_now};
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Metadata, Subscriber, span};

use super::calls::context_call;
use super::world::World;

/// More turns than any of the calls takes.
const TURNS: usize = 60;

/// What a call fails with: an error of this crate, or of the commands that ask.
pub type Failure = Box<dyn Error>;

/// What a call answers.
pub enum Answer {
    /// `undefined`, at once.
    Nothing,
    /// At once.
    Now(Result<Value, Failure>),
    Later(LocalBoxFuture<'static, Result<Value, Failure>>),
}

impl Answer {
    pub fn later(work: impl Future<Output = Result<Value, Failure>> + 'static) -> Self {
        Self::Later(Box::pin(work))
    }
}

/// The arguments of a call.
pub struct Values<'a>(&'a [Value]);

impl Values<'_> {
    /// An argument as it was recorded. A missing one is `null`.
    pub fn raw(&self, index: usize) -> Value {
        self.0.get(index).cloned().unwrap_or_default()
    }

    /// An argument as the port's own type.
    pub fn get<T: DeserializeOwned>(&self, index: usize) -> T {
        let value = self.raw(index);
        serde_json::from_value(value.clone())
            .unwrap_or_else(|error| panic!("argument {index}, {value}: {error}"))
    }
}

/// Plain data with its keys in order.
fn sorted(value: Value) -> Value {
    match value {
        Value::Array(items) => items.into_iter().map(sorted).collect(),
        Value::Object(members) => {
            let ordered: BTreeMap<String, Value> = members.into_iter().collect();
            let members = ordered
                .into_iter()
                .map(|(key, member)| (key, sorted(member)));
            Value::Object(members.collect::<Map<_, _>>())
        }
        other => other,
    }
}

/// The list of what was asked. Its copies are the same list.
#[derive(Clone, Default)]
pub struct Log(Arc<Mutex<Vec<Value>>>);

impl Log {
    pub fn add(&self, event: Value) {
        self.0.lock().unwrap().push(sorted(event));
    }

    pub fn take(&self) -> Vec<Value> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

struct Message(String);

impl Visit for Message {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        if field.name() == "message" {
            write!(self.0, "{value:?}").unwrap();
        }
    }
}

/// `console.warn` and `console.error` go to the same list.
impl Subscriber for Log {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.target().starts_with("kangentic_agent_core")
    }

    fn new_span(&self, _span: &span::Attributes<'_>) -> span::Id {
        span::Id::from_u64(1)
    }

    fn record(&self, _span: &span::Id, _values: &span::Record<'_>) {}

    fn record_follows_from(&self, _span: &span::Id, _follows: &span::Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut message = Message(String::new());
        event.record(&mut message);
        let level = if *event.metadata().level() == Level::ERROR {
            "error"
        } else {
            "warn"
        };
        self.add(json!([level, message.0]));
    }

    fn enter(&self, _span: &span::Id) {}

    fn exit(&self, _span: &span::Id) {}
}

/// Lets everything that can go on do so. The clock stands still meanwhile, because this never waits.
async fn settle() {
    for _ in 0..TURNS {
        yield_now().await;
    }
}

async fn play(log: Log, scene: Value, steps: Vec<Vec<Value>>) -> Vec<Value> {
    let world = World::new(&scene, log.clone());
    let context = Rc::new(ProjectContext::of(world.app(), "p1").unwrap().unwrap());
    let answers: Rc<RefCell<BTreeMap<usize, Value>>> = Rc::default();
    let mut recorded = Vec::new();
    for (index, step) in steps.iter().enumerate() {
        let ended = move |result: Result<Value, Failure>| match result {
            Ok(Value::Null) => json!(["done", index]),
            Ok(value) => json!(["answer", index, value]),
            Err(error) => json!(["threw", index, error.to_string()]),
        };
        let values = Values(&step[1..]);
        match step[0].as_str().unwrap() {
            "tick" => tokio::time::advance(Duration::from_millis(values.get(0))).await,
            method => match context_call(&context, &log, method, &values) {
                Answer::Nothing => {}
                Answer::Now(result) => {
                    answers.borrow_mut().insert(index, ended(result));
                }
                Answer::Later(work) => {
                    let answers = answers.clone();
                    spawn_local(async move {
                        let answer = ended(work.await);
                        answers.borrow_mut().insert(index, answer);
                    });
                }
            },
        }
        settle().await;
        let mut events = log.take();
        events.extend(answers.take().into_values().map(sorted));
        recorded.push(Value::Array(events));
    }
    recorded
}

/// Repeats every list of a recording.
pub fn replay(fixture: &str) {
    for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
        let log = Log::default();
        kangentic_port_fixtures::keep_every_line();
        let _logging = tracing::subscriber::set_default(log.clone());
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .unwrap();
        let played = play(log, case.argument(0), case.argument(1));
        case.assert_returns(&LocalSet::new().block_on(&runtime, played));
    }
}
