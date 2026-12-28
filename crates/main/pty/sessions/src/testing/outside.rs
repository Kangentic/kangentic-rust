//! What a story decides about the app and the computer around the sessions: `recordings/app.ts`.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::UsageEvents;
use kangentic_pty_host::scheduling_gap::{GapMark, GapSource, SchedulingGap};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::{FakeMain, StoryLog};
use crate::reports::network::{LookupError, Network, NetworkCheck};

/// Notes what is reported and counted.
struct FakeApp {
    log: StoryLog,
    is_shutting_down: AtomicBool,
}

impl ErrorReports for FakeApp {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        let error = error.error();
        // Only a stack that the story made up is in the recording.
        let stack = error
            .stack
            .as_ref()
            .filter(|stack| stack.contains("at recorded"));
        self.log.note(json!([
            "report",
            error.name,
            error.message,
            stack,
            details.tags,
            details.contexts,
            details.fingerprint,
            details.level.as_str(),
        ]));
        true
    }

    fn is_shutting_down(&self) -> bool {
        self.is_shutting_down.load(Ordering::Relaxed)
    }
}

impl UsageEvents for FakeApp {
    fn track_event(&self, name: &str, props: Option<UmamiProps>) {
        self.log.note(json!(["count", name, props]));
    }

    fn client_id(&self) -> Option<String> {
        None
    }
}

/// `None` is no terminal host.
#[derive(Default)]
struct FakeGap(Mutex<Option<SchedulingGap>>);

impl GapSource for FakeGap {
    fn mark(&self) -> GapMark {
        GapMark {
            host_run: self.0.lock().unwrap().map(|_| 1),
            seen: 0,
        }
    }

    fn since(&self, _mark: &GapMark) -> SchedulingGap {
        self.0.lock().unwrap().unwrap_or(SchedulingGap::Unknown)
    }
}

/// `Lookup` of the recordings.
type Lookup = (Option<String>, u64);

/// The step `network` of a story.
#[derive(Deserialize)]
#[serde(default)]
struct NetworkState {
    offline: Value,
    lookups: VecDeque<Lookup>,
}

impl Default for NetworkState {
    fn default() -> Self {
        Self {
            offline: json!(false),
            lookups: [(None, 0)].into(),
        }
    }
}

struct FakeNetwork {
    state: RefCell<NetworkState>,
    timers: Rc<kangentic_activity_tracking::Timers>,
}

impl Network for FakeNetwork {
    fn is_offline(&self) -> bool {
        // A question that fails says nothing.
        self.state.borrow().offline == json!(true)
    }

    fn look_up(&self, _host: &str) -> LocalBoxFuture<'static, Result<(), LookupError>> {
        let lookups = &mut self.state.borrow_mut().lookups;
        let (code, delay) = if lookups.len() > 1 {
            lookups.pop_front().unwrap()
        } else {
            lookups[0].clone()
        };
        let found = match code.as_deref() {
            None => Ok(()),
            // It fails as it starts.
            Some("throws") => return after(&self.timers, 0, Err(LookupError(None))),
            Some("") => Err(LookupError(None)),
            Some(_) => Err(LookupError(code)),
        };
        after(&self.timers, delay, found)
    }
}

/// The value, once the time has passed.
pub fn after<T: 'static>(
    timers: &kangentic_activity_tracking::Timers,
    milliseconds: u64,
    value: T,
) -> LocalBoxFuture<'static, T> {
    if milliseconds == 0 {
        return std::future::ready(value).boxed_local();
    }
    let (send, sent) = tokio::sync::oneshot::channel();
    timers.after(Duration::from_millis(milliseconds), move || {
        let _ = send.send(());
    });
    async move {
        sent.await.unwrap();
        value
    }
    .boxed_local()
}

pub struct FakeOutside {
    app: Arc<FakeApp>,
    gap: Arc<FakeGap>,
    network: Rc<FakeNetwork>,
    pub network_check: Rc<NetworkCheck>,
}

impl FakeOutside {
    pub fn new(fake: &FakeMain) -> Self {
        let network = Rc::new(FakeNetwork {
            state: RefCell::default(),
            timers: fake.timers.clone(),
        });
        Self {
            app: Arc::new(FakeApp {
                log: fake.log.clone(),
                is_shutting_down: AtomicBool::default(),
            }),
            gap: Arc::default(),
            network_check: NetworkCheck::new(fake.main(), network.clone()),
            network,
        }
    }

    pub fn errors(&self) -> Arc<dyn ErrorReports> {
        self.app.clone()
    }

    pub fn usage(&self) -> Arc<dyn UsageEvents> {
        self.app.clone()
    }

    pub fn gap(&self) -> Arc<dyn GapSource> {
        self.gap.clone()
    }

    /// Takes the step when it is one of these.
    pub fn take_step(&self, step: &Step) -> bool {
        match step.name() {
            "network" => *self.network.state.borrow_mut() = step.get(1),
            "gap" => *self.gap.0.lock().unwrap() = step.get(1),
            "quit" => self.app.is_shutting_down.store(true, Ordering::Relaxed),
            _ => return false,
        }
        true
    }
}

/// One step of a story: its name, and its values.
#[derive(Deserialize)]
#[serde(transparent)]
pub struct Step(Vec<Value>);

impl Step {
    pub fn name(&self) -> &str {
        self.0[0].as_str().unwrap()
    }

    /// All that follows the name.
    pub fn values(&self) -> &[Value] {
        &self.0[1..]
    }

    pub fn text(&self, index: usize) -> &str {
        self.0[index].as_str().unwrap()
    }

    /// The value at the index. One that is not there reads as `null`.
    pub fn get<T: DeserializeOwned>(&self, index: usize) -> T {
        let value = self.0.get(index).cloned().unwrap_or_default();
        serde_json::from_value(value.clone()).unwrap_or_else(|error| panic!("{error}: {value}"))
    }
}
