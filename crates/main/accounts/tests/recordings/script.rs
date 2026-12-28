//! `fixtures/record/script.ts`: what the recordings of the parts that run on their own share.

use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::Duration;

use kangentic_accounts::report::AccountReports;
use kangentic_agent_common::Platform;
use kangentic_agent_launch::accounts::AnyError;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::UsageEvents;
use kangentic_config::outside::Later;
use serde_json::{Map, Value, json};
use tokio::sync::oneshot;

use crate::lock;

/// Runs the work on one thread, on a clock that stands still until it is moved.
pub fn replay<Answer>(work: impl Future<Output = Answer>) -> Answer {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap();
    tokio::task::LocalSet::new().block_on(&runtime, work)
}

/// Lets every task that is ready run.
pub async fn settle() {
    for _ in 0..200 {
        tokio::task::yield_now().await;
    }
}

/// Lets the tasks that are ready run first. Those that wait here go on in the order they came, which
/// `yield_now` does not promise.
async fn turn() {
    let mut waited = false;
    std::future::poll_fn(|context| {
        if std::mem::replace(&mut waited, true) {
            return Poll::Ready(());
        }
        context.waker().wake_by_ref();
        Poll::Pending
    })
    .await;
}

/// Moves the clock in small steps, so that each timer runs at its own time.
pub async fn wait(total: Duration, step: Duration, mut before: impl FnMut()) {
    let mut passed = Duration::ZERO;
    while passed < total {
        before();
        tokio::time::advance(step).await;
        settle().await;
        passed += step;
    }
}

/// `Object.assign`
pub fn assign(target: &mut Value, more: &Value) {
    let (target, more) = (target.as_object_mut().unwrap(), more.as_object().unwrap());
    target.extend(
        more.iter()
            .map(|(name, value)| (name.clone(), value.clone())),
    );
}

pub fn text(value: &Value, name: &str) -> String {
    value[name].as_str().unwrap().to_owned()
}

#[derive(Default)]
struct State {
    told: Vec<Value>,
    answers: Vec<(usize, Value)>,
    asked: usize,
    held: HashMap<String, VecDeque<oneshot::Sender<()>>>,
    failing: HashSet<String>,
}

#[derive(Default)]
pub struct Outside(Mutex<State>);

impl Outside {
    /// Holds a call back, lets one go on, or fails the next. False when the step is another one.
    pub fn step(&self, step: &Value) -> bool {
        let mut state = lock(&self.0);
        if let Some(name) = step["hold"].as_str() {
            state.held.entry(name.to_owned()).or_default();
        } else if let Some(name) = step["release"].as_str() {
            if let Some(held) = state.held.get_mut(name).and_then(VecDeque::pop_front) {
                held.send(()).unwrap();
            }
        } else if let Some(name) = step["fail"].as_str() {
            state.failing.insert(name.to_owned());
        } else {
            return false;
        }
        true
    }

    pub fn tell(&self, told: Value) {
        lock(&self.0).told.push(told);
    }

    /// Fails when the call of this name was to fail.
    pub fn outcome(&self, name: &str) -> Result<(), AnyError> {
        let fails = lock(&self.0).failing.remove(name);
        if fails {
            Err(format!("{name} failed").into())
        } else {
            Ok(())
        }
    }

    /// A call that answers at once. Its name comes first.
    pub fn now(&self, told: Value) -> Result<(), AnyError> {
        let name = told[0].as_str().unwrap().to_owned();
        self.tell(told);
        self.outcome(&name)
    }

    pub fn later<Answer: Send + 'static>(
        self: &Arc<Self>,
        told: Value,
        answer: impl FnOnce() -> Answer + Send + 'static,
    ) -> Later<Result<Answer, AnyError>> {
        let name = told[0].as_str().unwrap().to_owned();
        let held = {
            let mut state = lock(&self.0);
            state.told.push(told);
            state.held.get_mut(&name).map(|held| {
                let (release, released) = oneshot::channel();
                held.push_back(release);
                released
            })
        };
        let outside = Arc::clone(self);
        Box::pin(async move {
            turn().await;
            if let Some(held) = held {
                held.await?;
            }
            outside.outcome(&name)?;
            Ok(answer())
        })
    }

    /// Keeps what a call of the part itself answers, whenever that comes.
    pub fn answer<Failure: Into<AnyError> + Send + 'static>(
        self: &Arc<Self>,
        asked: Result<impl Future<Output = Result<Value, Failure>> + Send + 'static, Failure>,
    ) {
        let number = {
            let mut state = lock(&self.0);
            state.asked += 1;
            state.asked - 1
        };
        let outside = Arc::clone(self);
        let keep = move |answer: Result<Value, Failure>| {
            let value =
                answer.unwrap_or_else(|error| json!({ "failed": error.into().to_string() }));
            lock(&outside.0).answers.push((number, value));
        };
        match asked {
            Ok(asked) => drop(tokio::spawn(async move { keep(asked.await) })),
            Err(error) => keep(Err(error)),
        }
    }

    /// What happened since the last time, with the answers in the order they were asked for.
    pub fn take(&self) -> Map<String, Value> {
        let mut state = lock(&self.0);
        let mut answers = std::mem::take(&mut state.answers);
        answers.sort_by_key(|(number, _)| *number);
        let answers: Vec<Value> = answers.into_iter().map(|answer| json!(answer)).collect();
        let mut taken = Map::new();
        taken.insert("told".to_owned(), json!(std::mem::take(&mut state.told)));
        taken.insert("answers".to_owned(), json!(answers));
        taken
    }
}

/// Keeps what would be sent to the developers.
#[derive(Default)]
pub struct Sent {
    pub reports: Mutex<Vec<(Caught, ReportDetails)>>,
    pub events: Mutex<Vec<(String, UmamiProps)>>,
}

impl ErrorReports for Sent {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        lock(&self.reports).push((error.clone(), details));
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

impl UsageEvents for Sent {
    fn track_event(&self, name: &str, props: Option<UmamiProps>) {
        lock(&self.events).push((name.to_owned(), props.unwrap_or_default()));
    }

    fn client_id(&self) -> Option<String> {
        None
    }
}

impl Sent {
    pub fn reports_into(self: &Arc<Self>) -> Arc<AccountReports> {
        Arc::new(AccountReports::new(
            Arc::<Self>::clone(self),
            Arc::<Self>::clone(self),
            Platform::Linux,
        ))
    }

    /// The stage of each report of a failure.
    pub fn stages(&self) -> Vec<String> {
        lock(&self.reports)
            .iter()
            .map(|(_, details)| details.tags["stage"].clone())
            .collect()
    }
}
