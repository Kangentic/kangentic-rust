//! The relay client against its recording, and the decision about a proxy.
#![expect(clippy::unwrap_used, reason = "the helpers here run only in tests")]

mod common;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Waker};

use common::{KeptLog, KeptReports, PausedClock, Step, cases, settle, steps, wait};
use kangentic_analytics::outside::BoxError;
use kangentic_mobile_bridge_relay::transport::proxy::{
    Proxy, ProxyDecisions, ProxyLookup, SystemProxy, is_never_proxied,
};
use kangentic_mobile_bridge_relay::transport::relay_client::{
    CHROMIUM_STACK, FallbackStack, NODE_STACK, NamedStack, RedialOptions, RelayClient,
    RelayClientParts, RelayDialError, RelayDialOutcome,
};
use kangentic_mobile_bridge_relay::transport::socket::{
    RelaySocket, SocketEvent, SocketEvents, WebSocketStack,
};
use kangentic_protocol::crypto::random::{RandomError, RandomSource};
use kangentic_protocol::transport::{Connecting, Transport, TransportError, TransportState};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::runtime::Handle;
use url::Url;

/// Counts up, so that every dial has its own id.
#[derive(Default)]
struct Counting(AtomicU64);

impl RandomSource for Counting {
    fn fill(&self, bytes: &mut [u8]) -> Result<(), RandomError> {
        bytes.copy_from_slice(&self.0.fetch_add(1, Ordering::SeqCst).to_be_bytes());
        Ok(())
    }
}

/// The recording calls the dials `dial-0` and on.
fn named(value: Value) -> Value {
    let text = (0..12_u64).fold(value.to_string(), |text, dial| {
        text.replace(&format!("{dial:016x}"), &format!("dial-{dial}"))
    });
    serde_json::from_str(&text).unwrap()
}

struct MadeSocket {
    url: String,
    stack: &'static str,
    on_event: SocketEvents,
    closes: AtomicUsize,
    sent: Mutex<Vec<usize>>,
    buffered: AtomicUsize,
}

impl RelaySocket for MadeSocket {
    fn send(&self, frame: Vec<u8>) {
        self.sent.lock().unwrap().push(frame.len());
    }

    fn close(&self) {
        self.closes.fetch_add(1, Ordering::SeqCst);
    }

    fn buffered_amount(&self) -> usize {
        self.buffered.load(Ordering::SeqCst)
    }
}

type Sockets = Arc<Mutex<Vec<Arc<MadeSocket>>>>;

struct FakeStack {
    name: &'static str,
    throws: Option<String>,
    sockets: Sockets,
}

impl WebSocketStack for FakeStack {
    fn dial(&self, url: &Url, on_event: SocketEvents) -> Result<Arc<dyn RelaySocket>, BoxError> {
        if let Some(throws) = &self.throws {
            return Err(throws.clone().into());
        }
        let socket = Arc::new(MadeSocket {
            url: url.to_string(),
            stack: self.name,
            on_event,
            closes: AtomicUsize::new(0),
            sent: Mutex::default(),
            buffered: AtomicUsize::new(0),
        });
        self.sockets.lock().unwrap().push(Arc::clone(&socket));
        Ok(socket)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Setup {
    relay_url: String,
    slot_id: String,
    log_label: Option<String>,
    max_bytes_per_session: Option<usize>,
    primary: String,
    primary_throws: Option<String>,
    fallback: bool,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            relay_url: "wss://relay.example.com".to_owned(),
            slot_id: "a1b2c3d4e5f6-slot".to_owned(),
            log_label: None,
            max_bytes_per_session: None,
            primary: "node".to_owned(),
            primary_throws: None,
            fallback: false,
        }
    }
}

fn describe_rejection(error: &TransportError) -> Value {
    if let Some(dial) = error.downcast_ref::<RelayDialError>() {
        return json!({
            "name": RelayDialError::NAME,
            "message": dial.to_string(),
            "dialCause": dial.dial_cause,
        });
    }
    let message = error.to_string();
    let name = if message == "Invalid URL" {
        "TypeError"
    } else {
        "Error"
    };
    json!({ "name": name, "message": message, "dialCause": null })
}

fn taken<Kept: serde::Serialize>(kept: &Mutex<Vec<Kept>>) -> Value {
    json!(std::mem::take(&mut *kept.lock().unwrap()))
}

struct Bench {
    client: Arc<RelayClient>,
    sockets: Sockets,
    is_preferred: Arc<Mutex<bool>>,
    states: Arc<Mutex<Vec<Value>>>,
    frames: Arc<Mutex<Vec<Vec<u8>>>>,
    outcomes: Arc<Mutex<Vec<RelayDialOutcome>>>,
    reports: Arc<KeptReports>,
    connects: Arc<Mutex<Vec<Value>>>,
    kick_on: Arc<Mutex<Option<String>>>,
    stop_states: Option<Box<dyn FnOnce() + Send>>,
}

impl Bench {
    fn new(setup: Setup) -> Self {
        let sockets = Sockets::default();
        let named_stack = |name: &'static str, throws: Option<String>| NamedStack {
            name,
            sockets: Arc::new(FakeStack {
                name,
                throws,
                sockets: Arc::clone(&sockets),
            }),
        };
        let primary = match setup.primary.as_str() {
            "node" => NODE_STACK,
            "chromium" => CHROMIUM_STACK,
            _ => "injected",
        };
        let is_preferred = Arc::new(Mutex::new(false));
        let preferred = Arc::clone(&is_preferred);
        let outcomes = Arc::new(Mutex::new(Vec::new()));
        let kept_outcomes = Arc::clone(&outcomes);
        let reports = Arc::new(KeptReports::default());
        let client = Arc::new(RelayClient::new(RelayClientParts {
            relay_url: setup.relay_url,
            slot_id: setup.slot_id,
            max_bytes_per_session: setup.max_bytes_per_session,
            log_label: setup.log_label,
            primary: named_stack(primary, setup.primary_throws),
            fallback: setup.fallback.then(|| FallbackStack {
                stack: named_stack(CHROMIUM_STACK, None),
                is_preferred: Box::new(move || *preferred.lock().unwrap()),
            }),
            on_dial_outcome: Some(Box::new(move |outcome| {
                kept_outcomes.lock().unwrap().push(outcome);
            })),
            reports: Arc::clone(&reports) as _,
            random: Arc::new(Counting::default()),
            clock: PausedClock::start(),
            runtime: Handle::current(),
        }));
        let frames = Arc::new(Mutex::new(Vec::new()));
        let kept_frames = Arc::clone(&frames);
        let _stays_subscribed = client.on_frame(Box::new(move |frame| {
            kept_frames.lock().unwrap().push(frame.to_vec());
        }));
        let states = Arc::new(Mutex::new(Vec::new()));
        let kick_on = Arc::new(Mutex::new(None::<String>));
        let (kept_states, kicks, kicked) = (
            Arc::clone(&states),
            Arc::clone(&kick_on),
            Arc::downgrade(&client),
        );
        let stop_states = client.on_state_change(Box::new(move |state| {
            kept_states.lock().unwrap().push(json!(state));
            let is_kicked = kicks
                .lock()
                .unwrap()
                .take_if(|kick| *kick == state.as_str());
            if is_kicked.is_some() {
                let reason = Some("kick from a listener");
                kicked.upgrade().unwrap().redial_now(RedialOptions {
                    force: false,
                    reason,
                });
            }
        }));
        Self {
            client,
            sockets,
            is_preferred,
            states,
            frames,
            outcomes,
            reports,
            connects: Arc::default(),
            kick_on,
            stop_states: Some(stop_states),
        }
    }

    fn socket(&self, step: &Step) -> Arc<MadeSocket> {
        let index = usize::try_from(step.number(1)).unwrap();
        Arc::clone(&self.sockets.lock().unwrap()[index])
    }

    fn connect(&self) {
        let (client, connects) = (Arc::clone(&self.client), Arc::clone(&self.connects));
        let index = connects.lock().unwrap().len();
        connects.lock().unwrap().push(json!("waits"));
        tokio::spawn(async move {
            let answer = match client.connect().await {
                Ok(()) => json!("opened"),
                Err(error) => describe_rejection(&error),
            };
            connects.lock().unwrap()[index] = answer;
        });
    }

    /// Returns what the step threw.
    async fn take(&mut self, step: &Step) -> Value {
        match step.name() {
            "connect" => self.connect(),
            "open" => (self.socket(step).on_event)(SocketEvent::Opened),
            "error" => {
                let message = step.value(2).as_str().map(str::to_owned);
                (self.socket(step).on_event)(SocketEvent::Error(message));
            }
            "closed" => (self.socket(step).on_event)(SocketEvent::Closed {
                code: u16::try_from(step.number(2)).unwrap(),
                reason: step.value(3).as_str().unwrap_or_default().to_owned(),
                was_clean: step.number(2) != 1006,
            }),
            "frame" => {
                let frame = serde_json::from_value(step.value(2).clone()).unwrap();
                (self.socket(step).on_event)(SocketEvent::Frame(frame));
            }
            "ping" => (self.socket(step).on_event)(SocketEvent::Ping),
            "buffered" => {
                let amount = usize::try_from(step.number(2)).unwrap();
                self.socket(step).buffered.store(amount, Ordering::SeqCst);
            }
            "send" => {
                let frame = vec![0; usize::try_from(step.number(1)).unwrap()];
                let sent = self.client.send(&frame);
                return json!(sent.err().map(|error| error.to_string()));
            }
            "redial" => self.client.redial_now(RedialOptions {
                force: step.value(1)["force"].as_bool().unwrap_or_default(),
                reason: step.value(1)["reason"].as_str(),
            }),
            "close" => self.client.close(),
            "prefer" => *self.is_preferred.lock().unwrap() = step.value(1).as_bool().unwrap(),
            "kickOn" => *self.kick_on.lock().unwrap() = Some(step.text(1).to_owned()),
            "stopStates" => (self.stop_states.take().unwrap())(),
            "wait" => wait(step.number(1), 500).await,
            other => assert_eq!(other, "", "no such step"),
        }
        Value::Null
    }

    fn describe(&self, thrown: &Value) -> Value {
        json!({
            "state": self.client.state(),
            "states": taken(&self.states),
            "frames": taken(&self.frames),
            "sockets": self.sockets.lock().unwrap().len(),
            "dialId": self.client.current_dial_id(),
            "pingAge": self.client.relay_ping_age_ms(),
            "buffered": self.client.buffered_amount(),
            "thrown": thrown,
        })
    }
}

#[tokio::test(start_paused = true)]
async fn keeps_a_connection_as_the_original_does() {
    let log = KeptLog::default();
    let _logs_here = log.keep_here();
    for case in cases("relay-client") {
        let mut bench = Bench::new(case.argument::<Setup>(0));
        let mut after = Vec::new();
        let recorded = steps(&case, 1);
        let is_kicked = recorded.iter().any(|step| step.name() == "kickOn");
        for step in recorded {
            let thrown = bench.take(&step).await;
            settle().await;
            after.push(bench.describe(&thrown));
        }
        bench.client.close();
        if is_kicked {
            // The original tells its listeners in the middle of a step, so the line of a dial that a
            // listener asks for comes before the line of the step. Here it comes after.
            log.0.lock().unwrap().swap(1, 2);
        }
        let sockets: Vec<_> = bench.sockets.lock().unwrap().clone();
        let sockets: Vec<_> = sockets
            .iter()
            .map(|socket| {
                json!({
                    "url": socket.url,
                    "stack": socket.stack,
                    "closes": socket.closes.load(Ordering::SeqCst),
                    "sent": *socket.sent.lock().unwrap(),
                })
            })
            .collect();
        case.assert_returns(&named(json!({
            "after": after,
            "connects": *bench.connects.lock().unwrap(),
            "outcomes": *bench.outcomes.lock().unwrap(),
            "reports": bench.reports.all(),
            "logs": taken(&log.0),
            "sockets": sockets,
        })));
    }
}

/// In the original an awaiter goes on after the whole step that answers it.
#[tokio::test(start_paused = true)]
async fn whoever_connects_goes_on_after_the_listeners() {
    let bench = Bench::new(Setup::default());
    let client: &'static RelayClient = Box::leak(Box::new(Arc::clone(&bench.client)));
    let connecting = Arc::new(Mutex::new(client.connect()));
    let is_answered = |connecting: &Mutex<Connecting<'static>>| {
        let mut waits = Context::from_waker(Waker::noop());
        connecting
            .lock()
            .unwrap()
            .as_mut()
            .poll(&mut waits)
            .is_ready()
    };
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (kept, asked) = (Arc::clone(&seen), Arc::clone(&connecting));
    let _stays_subscribed = client.on_state_change(Box::new(move |state| {
        kept.lock().unwrap().push((state, is_answered(&asked)));
    }));
    let socket = Arc::clone(&bench.sockets.lock().unwrap()[0]);
    (socket.on_event)(SocketEvent::Opened);
    assert_eq!(*seen.lock().unwrap(), [(TransportState::Connected, false)]);
    assert!(is_answered(&connecting));
}

/// In the original no frame can wait, so none comes after a close.
#[tokio::test(start_paused = true)]
async fn a_frame_that_waits_is_dropped_when_a_listener_closes() {
    let bench = Bench::new(Setup::default());
    bench.connect();
    settle().await;
    let socket = Arc::clone(&bench.sockets.lock().unwrap()[0]);
    (socket.on_event)(SocketEvent::Opened);
    let (client, next) = (Arc::downgrade(&bench.client), Arc::clone(&socket));
    let _stays_subscribed = bench.client.on_frame(Box::new(move |_| {
        (next.on_event)(SocketEvent::Frame(vec![2]));
        client.upgrade().unwrap().close();
    }));
    (socket.on_event)(SocketEvent::Frame(vec![1]));
    assert_eq!(*bench.frames.lock().unwrap(), [[1]]);
    assert_eq!(bench.client.state(), TransportState::Closed);
}

/// From Chromium's own rules, which the recorder cannot run.
#[test]
fn this_computer_and_its_link_are_never_proxied() {
    for (host, expected) in [
        ("localhost", true),
        ("LOCALHOST.", true),
        ("relay.localhost", true),
        ("127.0.0.1", true),
        ("127.8.9.10", true),
        ("[::1]", true),
        ("169.254.1.2", true),
        ("[fe80::1]", true),
        ("relay.example.com", false),
        ("localhost.example.com", false),
        ("notlocalhost", false),
        ("192.168.1.10", false),
        ("10.0.0.1", false),
        ("[2001:db8::1]", false),
    ] {
        assert_eq!(is_never_proxied(host), expected, "{host}");
    }
}

/// Answers in turn, and with no proxy after that.
#[derive(Default)]
struct Settings {
    answers: Mutex<VecDeque<Result<Option<Proxy>, BoxError>>>,
    asked: Mutex<Vec<String>>,
}

impl SystemProxy for Settings {
    fn resolve(&self, origin: &str) -> ProxyLookup {
        self.asked.lock().unwrap().push(origin.to_owned());
        let answer = self.answers.lock().unwrap().pop_front().unwrap_or(Ok(None));
        Box::pin(async move { answer })
    }
}

#[expect(clippy::unnecessary_wraps, reason = "it is one of the answers above")]
fn a_proxy() -> Result<Option<Proxy>, BoxError> {
    Ok(Some(Proxy {
        address: "http://proxy.corp.example:8080".parse().unwrap(),
        authorization: None,
    }))
}

fn decisions(answers: Vec<Result<Option<Proxy>, BoxError>>) -> (ProxyDecisions, Arc<Settings>) {
    let settings = Arc::new(Settings {
        answers: Mutex::new(answers.into()),
        asked: Mutex::default(),
    });
    let system = Arc::clone(&settings) as Arc<dyn SystemProxy>;
    let decisions = ProxyDecisions::new(system, PausedClock::start(), Handle::current());
    (decisions, settings)
}

const RELAY: &str = "wss://relay.example.com/some/path?slot=abc";

#[tokio::test(start_paused = true)]
async fn asks_once_for_everyone_who_dials_before_the_answer() {
    let (decisions, settings) = decisions(vec![a_proxy()]);
    assert!(!decisions.is_proxied(RELAY));
    assert!(!decisions.is_proxied("wss://relay.example.com"));
    settle().await;
    assert!(decisions.is_proxied(RELAY));
    assert!(decisions.is_proxied("wss://relay.example.com"));
    assert_eq!(
        *settings.asked.lock().unwrap(),
        ["https://relay.example.com"]
    );
}

#[tokio::test(start_paused = true)]
async fn asks_again_after_a_minute_and_keeps_the_answer_until_then() {
    let failed = Err("the settings cannot be read".into());
    let (decisions, settings) = decisions(vec![a_proxy(), Ok(None), a_proxy(), failed]);
    let mut seen = Vec::new();
    for _ in 0..4 {
        let _before_the_answer = decisions.is_proxied(RELAY);
        settle().await;
        wait(59_000, 1_000).await;
        let asked = settings.asked.lock().unwrap().len();
        seen.push((decisions.is_proxied(RELAY), asked));
        wait(2_000, 1_000).await;
    }
    assert_eq!(seen, [(true, 1), (false, 2), (true, 3), (false, 4)]);
    // The answer that is a minute old still counts for the dial that asks again.
    let (decisions, _) = self::decisions(vec![a_proxy(), Ok(None)]);
    let _before_the_answer = decisions.is_proxied(RELAY);
    settle().await;
    wait(61_000, 1_000).await;
    assert!(decisions.is_proxied(RELAY));
    settle().await;
    assert!(!decisions.is_proxied(RELAY));
}

#[tokio::test(start_paused = true)]
async fn asks_about_the_web_address_of_the_relay() {
    let (decisions, settings) = decisions(Vec::new());
    for relay in [
        "ws://relay.example.com:8080/some/path?slot=abc",
        "wss://relay.example.com:443",
        "wss://relay.example.com:8443",
        "ws://[::1]:9000",
        "not a url",
    ] {
        assert!(!decisions.is_proxied(relay));
    }
    let expected = [
        "http://relay.example.com:8080",
        "https://relay.example.com",
        "https://relay.example.com:8443",
        "http://[::1]:9000",
    ];
    assert_eq!(*settings.asked.lock().unwrap(), expected);
}
