//! Keeps one connection to the relay up.
//!
//! The relay joins the two ends that name the same slot. A slot is a label and no secret, because it
//! is part of the address, which every hop may log. The client still keeps it out of its own log.
//!
//! Whether an open connection still carries anything is not decided here. The session above reads
//! [`RelayClient::relay_ping_age_ms`] and calls [`RelayClient::redial_now`].

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kangentic_mobile_protocol::crypto::primitives::bytes_to_hex;
use kangentic_mobile_protocol::crypto::random::{RandomSource, random_array};
use kangentic_mobile_protocol::transport::{
    Connecting, FrameListener, StateListener, Transport, TransportError, TransportState, Unsubscribe,
};
use serde::Serialize;
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use url::Url;

use super::socket::{AddressError, RelaySocket, SocketEvent, WebSocketStack};
use crate::mobile_bridge::queue::Queue;
use crate::mobile_bridge::report::{BridgeReport, BridgeReports, Failure};
use crate::mobile_bridge::timers::Timers;
use crate::outside::Clock;
use crate::words::words;

const INITIAL_BACKOFF_MS: i64 = 500;
const MAX_BACKOFF_MS: i64 = 30_000;
const BACKOFF_MULTIPLIER: i64 = 2;
const DIAL_TIMEOUT_MS: i64 = 30_000;
/// The relay's code for a phone that did not come. It is ordinary, so it is no warning.
const RELAY_CLOSE_CODE_PARK_TIMEOUT: u16 = 4408;
const DEFAULT_MAX_BYTES_PER_SESSION: usize = 256 * 1024 * 1024;
/// One failed dial while the relay restarts does not change the stack.
const PRIMARY_FAILURES_BEFORE_FALLBACK: u32 = 2;
const FALLBACK_HOLD_MS: i64 = 30 * 60 * 1000;

/// The name of the first stack. It is the only one whose pings the session judges, and both names reach
/// the log and the breadcrumbs, so they stay as the original has them.
pub const NODE_STACK: &str = "node";
/// The stack that uses the computer's proxy and certificates.
pub const CHROMIUM_STACK: &str = "chromium";

/// A stack and its name.
#[derive(Clone)]
pub struct NamedStack {
    pub name: &'static str,
    pub sockets: Arc<dyn WebSocketStack>,
}

/// The stack for a network the first one cannot cross.
pub struct FallbackStack {
    pub stack: NamedStack,
    /// Read at every dial. `true` uses this stack at once, because a proxy is set.
    pub is_preferred: Box<dyn Fn() -> bool + Send + Sync>,
}

words! {
    DialResult {
        Opened = "opened",
        Failed = "failed",
        TimedOut = "timed_out",
    }
}

/// How one dial ended. One this computer ended itself has none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayDialOutcome {
    pub dial_id: String,
    pub stack: &'static str,
    pub outcome: DialResult,
}

/// Why a connection never opened. It names no address and no slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum RelayDialCause {
    Closed {
        error_first: bool,
        close_code: u16,
        stack: &'static str,
    },
    /// The client was closed.
    Aborted {
        stack: Option<&'static str>,
    },
    Timeout {
        stack: &'static str,
    },
    /// Another dial took its place.
    Abandoned {
        stack: Option<&'static str>,
    },
}

/// The network's failure, which is an expected one. The client has planned its next dial by then.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("Relay connection closed before it opened")]
pub struct RelayDialError {
    pub dial_cause: RelayDialCause,
}

impl RelayDialError {
    pub const NAME: &'static str = "RelayDialError";
}

#[derive(Debug, thiserror::Error)]
pub enum RelayClientError {
    #[error("Invalid URL")]
    InvalidUrl(#[source] url::ParseError),
    #[error("RelayClient.send() called while not connected")]
    NotConnected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RedialOptions<'a> {
    /// Gives up a connection that is open, or a dial that is under way.
    pub force: bool,
    /// For the log.
    pub reason: Option<&'a str>,
}

/// What a client is made with.
pub struct RelayClientParts {
    pub relay_url: String,
    pub slot_id: String,
    /// After this many bytes the client takes a new connection. 256 MiB when it is `None`.
    pub max_bytes_per_session: Option<usize>,
    /// Names the client in the log: a phone's short id, or `pairing`. Never the slot.
    pub log_label: Option<String>,
    pub primary: NamedStack,
    pub fallback: Option<FallbackStack>,
    pub on_dial_outcome: Option<Box<dyn Fn(RelayDialOutcome) + Send + Sync>>,
    pub reports: Arc<dyn BridgeReports>,
    pub random: Arc<dyn RandomSource>,
    pub clock: Arc<dyn Clock>,
    pub runtime: Handle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum TimerKey {
    Reconnect,
    DialWatchdog,
}

type DialSettled = oneshot::Sender<Result<(), TransportError>>;
/// The end of a dial, for whoever asked for it.
type SettledDial = (DialSettled, Result<(), TransportError>);

/// A dial, and the connection it became.
struct Dial {
    /// An event of any other dial is too late, and counts for nothing.
    number: u64,
    id: String,
    stack: &'static str,
    socket: Arc<dyn RelaySocket>,
    started_at: i64,
    /// The socket's error, with its text when it had one.
    error: Option<Option<String>>,
    last_ping_at: Option<i64>,
    /// Taken when the dial ends one way or the other.
    settled: Option<DialSettled>,
}

impl Dial {
    /// `None` when whoever asked knows already.
    fn settle(&mut self, result: Result<(), RelayDialCause>) -> Option<SettledDial> {
        let settled = self.settled.take()?;
        let result = result.map_err(|dial_cause| RelayDialError { dial_cause }.into());
        Some((settled, result))
    }

    /// For the log. Empty for a stack whose pings the original never sees.
    fn describe_relay_ping(&self, now: i64) -> String {
        match self.last_ping_at {
            _ if self.stack != NODE_STACK => String::new(),
            None => ", no relay ping seen".to_owned(),
            Some(last) => format!(", last relay ping {} s ago", rounded_seconds(now - last)),
        }
    }
}

const fn rounded_seconds(milliseconds: i64) -> i64 {
    (milliseconds + 500).div_euclid(1000)
}

/// What others are told. It waits in a queue, so that they hear it in order and with the lock free.
enum Notice {
    State(TransportState),
    Frame(Vec<u8>),
    Outcome(RelayDialOutcome),
    Report(BridgeReport),
    Settled(SettledDial),
}

struct State {
    transport_state: TransportState,
    dial: Option<Dial>,
    next_dial_number: u64,
    last_dial_id: Option<String>,
    last_dial_stack: Option<&'static str>,
    consecutive_primary_failures: u32,
    fallback_held_until: i64,
    reconnect_backoff_ms: i64,
    timers: Timers<TimerKey>,
    bytes_sent_this_session: usize,
    explicitly_closed: bool,
    connected_at: i64,
    notices: Arc<Queue<Notice>>,
    /// The dials this step ended. Whoever waits for one goes on after the listeners heard of the step.
    settled: Vec<SettledDial>,
}

impl State {
    fn set_state(&mut self, transport_state: TransportState) {
        if self.transport_state != transport_state {
            self.transport_state = transport_state;
            self.notices.push(Notice::State(transport_state));
        }
    }

    fn note_outcome(&mut self, dial_id: String, stack: &'static str, outcome: DialResult) {
        let outcome = RelayDialOutcome {
            dial_id,
            stack,
            outcome,
        };
        self.notices.push(Notice::Outcome(outcome));
    }

    /// Gives up the connection or the dial. Nothing it still says counts.
    fn abandon_dial(&mut self, cause: RelayDialCause) {
        if let Some(mut dial) = self.dial.take() {
            self.timers.clear(&TimerKey::DialWatchdog);
            dial.socket.close();
            self.settled.extend(dial.settle(Err(cause)));
        }
    }
}

/// Everyone who listens to one kind of event.
struct Listeners<Listener: ?Sized> {
    next: u64,
    all: Vec<(u64, Arc<Listener>)>,
}

impl<Listener: ?Sized> Default for Listeners<Listener> {
    fn default() -> Self {
        Self {
            next: 0,
            all: Vec::new(),
        }
    }
}

type Shelf<Listener> = Arc<Mutex<Listeners<Listener>>>;
type FrameShelf = Shelf<dyn Fn(&[u8]) + Send + Sync>;
type StateShelf = Shelf<dyn Fn(TransportState) + Send + Sync>;

fn listen<Listener: ?Sized + Send + Sync + 'static>(
    shelf: &Shelf<Listener>,
    listener: Box<Listener>,
) -> Unsubscribe {
    let id = {
        let mut listeners = shelf.lock().unwrap_or_else(PoisonError::into_inner);
        let id = listeners.next;
        listeners.next += 1;
        listeners.all.push((id, Arc::from(listener)));
        id
    };
    let shelf = Arc::downgrade(shelf);
    Box::new(move || {
        if let Some(shelf) = shelf.upgrade() {
            let mut listeners = shelf.lock().unwrap_or_else(PoisonError::into_inner);
            listeners.all.retain(|(listening, _)| *listening != id);
        }
    })
}

fn listening<Listener: ?Sized>(shelf: &Shelf<Listener>) -> Vec<Arc<Listener>> {
    let listeners = shelf.lock().unwrap_or_else(PoisonError::into_inner);
    listeners
        .all
        .iter()
        .map(|(_, listener)| Arc::clone(listener))
        .collect()
}

struct Shared {
    parts: RelayClientParts,
    log_prefix: String,
    state: Mutex<State>,
    notices: Arc<Queue<Notice>>,
    frame_listeners: FrameShelf,
    state_listeners: StateShelf,
}

/// The [`Transport`] of a phone. It dials again by itself until it is closed.
pub struct RelayClient(Arc<Shared>);

impl RelayClient {
    #[must_use]
    pub fn new(parts: RelayClientParts) -> Self {
        let label = parts.log_label.as_deref().unwrap_or("relay");
        let notices = Arc::<Queue<Notice>>::default();
        let state = State {
            transport_state: TransportState::Idle,
            dial: None,
            next_dial_number: 0,
            last_dial_id: None,
            last_dial_stack: None,
            consecutive_primary_failures: 0,
            fallback_held_until: 0,
            reconnect_backoff_ms: INITIAL_BACKOFF_MS,
            timers: Timers::new(parts.runtime.clone()),
            bytes_sent_this_session: 0,
            explicitly_closed: false,
            connected_at: 0,
            notices: Arc::clone(&notices),
            settled: Vec::new(),
        };
        Self(Arc::new(Shared {
            log_prefix: format!("[mobile-bridge/relay-client {label}]"),
            parts,
            state: Mutex::new(state),
            notices,
            frame_listeners: Shelf::default(),
            state_listeners: Shelf::default(),
        }))
    }

    /// The random id of the last dial, which the relay's own log has too.
    #[must_use]
    pub fn current_dial_id(&self) -> Option<String> {
        self.0.state().last_dial_id.clone()
    }

    /// How long ago the relay last pinged the open connection. `None` when it did not yet, or on a stack
    /// whose pings the original never sees.
    #[must_use]
    pub fn relay_ping_age_ms(&self) -> Option<i64> {
        let state = self.0.state();
        if state.transport_state != TransportState::Connected {
            return None;
        }
        let dial = state.dial.as_ref().filter(|dial| dial.stack == NODE_STACK)?;
        Some(self.0.parts.clock.now() - dial.last_ping_at?)
    }

    /// The bytes that wait to go out.
    #[must_use]
    pub fn buffered_amount(&self) -> usize {
        let state = self.0.state();
        state
            .dial
            .as_ref()
            .map_or(0, |dial| dial.socket.buffered_amount())
    }

    /// Dials at once instead of at the planned time. An open connection and a dial under way stay, unless
    /// the call forces it. Nothing happens on a client that is idle or closed.
    pub fn redial_now(&self, options: RedialOptions<'_>) {
        Shared::with_state(&self.0, |state| Shared::redial(&self.0, state, options));
    }
}

impl Transport for RelayClient {
    fn state(&self) -> TransportState {
        self.0.state().transport_state
    }

    /// Dials now, before the answer is waited for.
    ///
    /// A [`RelayDialError`] is the network's failure, and the client dials again by itself. Any other error
    /// was reported already. Every caller connects a client once. A second call takes the place of the dial
    /// or connection there is, where the original would keep both.
    fn connect(&self) -> Connecting<'_> {
        let settled = Shared::with_state(&self.0, |state| {
            state.explicitly_closed = false;
            Shared::dial(&self.0, state)
        });
        Box::pin(async move {
            settled.await.unwrap_or_else(|_| {
                let dial_cause = RelayDialCause::Aborted { stack: None };
                Err(RelayDialError { dial_cause }.into())
            })
        })
    }

    fn send(&self, frame: &[u8]) -> Result<(), TransportError> {
        Shared::with_state(&self.0, |state| {
            let is_connected = state.transport_state == TransportState::Connected;
            let Some(dial) = state.dial.as_ref().filter(|_| is_connected) else {
                return Err(RelayClientError::NotConnected.into());
            };
            let most = self.0.parts.max_bytes_per_session;
            let most = most.unwrap_or(DEFAULT_MAX_BYTES_PER_SESSION);
            if state.bytes_sent_this_session + frame.len() > most {
                let line = format!("per-socket byte cap ({most} bytes) reached; redialing");
                self.0.warn(&line);
                let options = RedialOptions {
                    force: true,
                    reason: Some("per-socket byte cap reached"),
                };
                Shared::redial(&self.0, state, options);
                return Ok(());
            }
            dial.socket.send(frame.to_vec());
            state.bytes_sent_this_session += frame.len();
            Ok(())
        })
    }

    /// Frames that listeners have not heard yet are dropped. This does not wait for a listener that is at
    /// one, because a listener may be the caller.
    fn close(&self) {
        Shared::with_state(&self.0, |state| {
            state.explicitly_closed = true;
            state.notices.retain(|notice| !matches!(notice, Notice::Frame(_)));
            state.timers.clear_all();
            let stack = state.last_dial_stack;
            state.abandon_dial(RelayDialCause::Aborted { stack });
            state.set_state(TransportState::Closed);
        });
    }

    fn on_frame(&self, listener: FrameListener) -> Unsubscribe {
        listen(&self.0.frame_listeners, listener)
    }

    fn on_state_change(&self, listener: StateListener) -> Unsubscribe {
        listen(&self.0.state_listeners, listener)
    }
}

impl Drop for RelayClient {
    /// A socket would stay open without its client.
    fn drop(&mut self) {
        if let Some(dial) = self.0.state().dial.take() {
            dial.socket.close();
        }
    }
}

fn failure_of_dial(error: &TransportError) -> Failure {
    let mut failure = Failure::of(&**error);
    if error.is::<AddressError>() {
        AddressError::NAME.clone_into(&mut failure.name);
    }
    failure
}

/// `searchParams.set`: in the place of the first one, without the others, or at the end.
fn set_parameter(parameters: &mut Vec<(String, String)>, name: &str, value: &str) {
    match parameters.iter().position(|(present, _)| present == name) {
        Some(first) => {
            value.clone_into(&mut parameters[first].1);
            let mut index = 0;
            parameters.retain(|(present, _)| {
                index += 1;
                index - 1 <= first || present != name
            });
        }
        None => parameters.push((name.to_owned(), value.to_owned())),
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes the state in one step, and then tells what came of it.
    fn with_state<Answer>(shared: &Arc<Self>, change: impl FnOnce(&mut State) -> Answer) -> Answer {
        let answer = {
            let mut state = shared.state();
            let answer = change(&mut state);
            for settled in std::mem::take(&mut state.settled) {
                state.notices.push(Notice::Settled(settled));
            }
            answer
        };
        shared.tell();
        answer
    }

    /// Empties the queue of notices. A call from inside a listener, or from another thread meanwhile,
    /// leaves its own to the call that is at it.
    fn tell(&self) {
        self.notices.drain(|notice| match notice {
            Notice::State(transport_state) => {
                for listener in listening(&self.state_listeners) {
                    listener(transport_state);
                }
            }
            Notice::Frame(frame) => {
                for listener in listening(&self.frame_listeners) {
                    listener(&frame);
                }
            }
            Notice::Outcome(outcome) => {
                if let Some(on_dial_outcome) = &self.parts.on_dial_outcome {
                    on_dial_outcome(outcome);
                }
            }
            Notice::Report(report) => self.parts.reports.report(report),
            Notice::Settled((settled, result)) => {
                // Whoever asked may have stopped waiting.
                let _unheard = settled.send(result);
            }
        });
    }

    fn info(&self, line: &str) {
        tracing::info!("{} {line}", self.log_prefix);
    }

    fn warn(&self, line: &str) {
        tracing::warn!("{} {line}", self.log_prefix);
    }

    fn without_slot(&self, detail: &str) -> String {
        detail.replace(&self.parts.slot_id, "<slot>")
    }

    fn redial(shared: &Arc<Self>, state: &mut State, options: RedialOptions<'_>) {
        let from = state.transport_state;
        if state.explicitly_closed || matches!(from, TransportState::Idle | TransportState::Closed) {
            return;
        }
        let reason = options.reason.unwrap_or("unspecified");
        state.reconnect_backoff_ms = INITIAL_BACKOFF_MS;
        if let Some(dial) = &state.dial {
            if !options.force {
                let line =
                    format!("redial kick ({reason}) skipped: a dial is in flight or the socket is open");
                return shared.info(&line);
            }
            let relay_ping = if from == TransportState::Connected {
                dial.describe_relay_ping(shared.parts.clock.now())
            } else {
                String::new()
            };
            shared.warn(&format!("forced redial ({reason}) from {from}{relay_ping}"));
            let stack = state.last_dial_stack;
            state.abandon_dial(RelayDialCause::Abandoned { stack });
        } else {
            shared.info(&format!("redial kick ({reason}) from {from}: dialing now"));
        }
        state.timers.clear(&TimerKey::Reconnect);
        Self::dial(shared, state);
    }

    /// Starts a dial. What is returned hears how it ended, and may be dropped.
    fn dial(shared: &Arc<Self>, state: &mut State) -> oneshot::Receiver<Result<(), TransportError>> {
        let (settled, answer) = oneshot::channel();
        let parts = &shared.parts;
        state.set_state(if state.transport_state == TransportState::Idle {
            TransportState::Connecting
        } else {
            TransportState::Reconnecting
        });
        let mut url = match Url::parse(&parts.relay_url) {
            Ok(url) => url,
            Err(error) => {
                state.set_state(TransportState::Closed);
                let failure = Failure {
                    code: Some("ERR_INVALID_URL"),
                    ..Failure::named("TypeError", "Invalid URL")
                };
                let report = BridgeReport::at("relay_url", failure);
                state.notices.push(Notice::Report(report));
                let error = RelayClientError::InvalidUrl(error).into();
                state.settled.push((settled, Err(error)));
                return answer;
            }
        };
        let dial_id = match random_array::<8>(&*parts.random) {
            Ok(bytes) => bytes_to_hex(&bytes),
            Err(error) => {
                state.settled.push((settled, Err(error.into())));
                return answer;
            }
        };
        state.last_dial_id = Some(dial_id.clone());
        let mut parameters: Vec<_> = url.query_pairs().into_owned().collect();
        set_parameter(&mut parameters, "slot", &parts.slot_id);
        set_parameter(&mut parameters, "role", "desktop");
        set_parameter(&mut parameters, "dial", &dial_id);
        url.query_pairs_mut().clear().extend_pairs(parameters);

        let stack = shared.choose_stack(state);
        state.last_dial_stack = Some(stack.name);
        let number = state.next_dial_number;
        state.next_dial_number += 1;
        let weak = Arc::downgrade(shared);
        let on_event = Box::new(move |event| {
            if let Some(shared) = weak.upgrade() {
                Self::with_state(&shared, |state| Self::on_event(&shared, state, number, event));
            }
        });
        match stack.sockets.dial(&url, on_event) {
            Ok(socket) => {
                state.dial = Some(Dial {
                    number,
                    id: dial_id,
                    stack: stack.name,
                    socket,
                    started_at: parts.clock.now(),
                    error: None,
                    last_ping_at: None,
                    settled: Some(settled),
                });
                Self::arm_dial_watchdog(shared, state);
            }
            Err(error) => {
                let report = BridgeReport::at("relay_socket_build", failure_of_dial(&error));
                state.notices.push(Notice::Report(report));
                shared.note_dial_failed(state, stack.name);
                let delay_ms = Self::schedule_reconnect(shared, state);
                shared.warn(&format!(
                    "dial failed: {}; redial in {delay_ms} ms, dial {dial_id} (via {})",
                    shared.without_slot(&error.to_string()),
                    stack.name
                ));
                state.note_outcome(dial_id, stack.name, DialResult::Failed);
                state.settled.push((settled, Err(error)));
            }
        }
        answer
    }

    fn on_event(shared: &Arc<Self>, state: &mut State, number: u64, event: SocketEvent) {
        let now = shared.parts.clock.now();
        let Some(dial) = state.dial.as_mut().filter(|dial| dial.number == number) else {
            return;
        };
        match event {
            SocketEvent::Opened => {
                state.settled.extend(dial.settle(Ok(())));
                let (dial_id, stack) = (dial.id.clone(), dial.stack);
                shared.info(&format!(
                    "connected after {} ms, dial {dial_id} (via {stack})",
                    now - dial.started_at
                ));
                state.timers.clear(&TimerKey::DialWatchdog);
                state.reconnect_backoff_ms = INITIAL_BACKOFF_MS;
                state.bytes_sent_this_session = 0;
                state.connected_at = now;
                state.note_outcome(dial_id, stack, DialResult::Opened);
                shared.note_dial_opened(state, stack, now);
                state.set_state(TransportState::Connected);
            }
            SocketEvent::Frame(frame) => state.notices.push(Notice::Frame(frame)),
            SocketEvent::Ping => dial.last_ping_at = Some(now),
            SocketEvent::Error(message) => dial.error = Some(message),
            SocketEvent::Closed {
                code,
                reason,
                was_clean,
            } => {
                if let Some(dial) = state.dial.take() {
                    Self::on_closed(shared, state, dial, code, &reason, was_clean);
                }
            }
        }
    }

    fn on_closed(
        shared: &Arc<Self>,
        state: &mut State,
        mut dial: Dial,
        code: u16,
        reason: &str,
        was_clean: bool,
    ) {
        let now = shared.parts.clock.now();
        state.timers.clear(&TimerKey::DialWatchdog);
        let was_connected = state.transport_state == TransportState::Connected;
        if !was_connected {
            shared.note_dial_failed(state, dial.stack);
        }
        let delay_ms = Self::schedule_reconnect(shared, state);
        let (dial_id, stack) = (&dial.id, dial.stack);
        if was_connected {
            let connected_for = rounded_seconds(now - state.connected_at);
            if code == RELAY_CLOSE_CODE_PARK_TIMEOUT {
                return shared.info(&format!(
                    "parked slot timed out (code {code}) after {connected_for} s; redial in {delay_ms} ms"
                ));
            }
            let relay_ping = dial.describe_relay_ping(now);
            return shared.warn(&format!(
                "closed: code={code} reason=\"{reason}\" clean={was_clean} after {connected_for} s \
                 connected{relay_ping}; redial in {delay_ms} ms, dial {dial_id}"
            ));
        }
        let detail = match &dial.error {
            Some(Some(message)) => message.clone(),
            _ if !reason.is_empty() => reason.to_owned(),
            Some(None) => "error event with no message".to_owned(),
            None => format!("close code {code}"),
        };
        shared.warn(&format!(
            "dial failed: {}; redial in {delay_ms} ms, dial {dial_id} (via {stack})",
            shared.without_slot(&detail)
        ));
        state.note_outcome(dial_id.clone(), stack, DialResult::Failed);
        let error_first = dial.error.is_some();
        let cause = RelayDialCause::Closed {
            error_first,
            close_code: code,
            stack,
        };
        state.settled.extend(dial.settle(Err(cause)));
    }

    /// Plans the next dial, and returns how long it waits. Each wait is twice the one before.
    fn schedule_reconnect(shared: &Arc<Self>, state: &mut State) -> i64 {
        let delay_ms = state.reconnect_backoff_ms;
        let weak = Arc::downgrade(shared);
        state.timers.arm(TimerKey::Reconnect, delay_ms, move |timer| {
            let Some(shared) = weak.upgrade() else { return };
            Self::with_state(&shared, |state| {
                if state.timers.take(&TimerKey::Reconnect, timer) {
                    Self::dial(&shared, state);
                }
            });
        });
        state.reconnect_backoff_ms = (delay_ms * BACKOFF_MULTIPLIER).min(MAX_BACKOFF_MS);
        state.set_state(TransportState::Reconnecting);
        delay_ms
    }

    /// Ends a dial that neither opens nor fails.
    fn arm_dial_watchdog(shared: &Arc<Self>, state: &mut State) {
        let weak = Arc::downgrade(shared);
        let watchdog = TimerKey::DialWatchdog;
        state.timers.arm(watchdog, DIAL_TIMEOUT_MS, move |timer| {
            let Some(shared) = weak.upgrade() else { return };
            Self::with_state(&shared, |state| {
                if !state.timers.take(&watchdog, timer) {
                    return;
                }
                let Some(dial) = &state.dial else { return };
                let (dial_id, stack) = (dial.id.clone(), dial.stack);
                state.abandon_dial(RelayDialCause::Timeout { stack });
                shared.note_dial_failed(state, stack);
                let delay_ms = Self::schedule_reconnect(&shared, state);
                shared.warn(&format!(
                    "dial timed out after {} s; redial in {delay_ms} ms, dial {dial_id} (via {stack})",
                    DIAL_TIMEOUT_MS / 1000
                ));
                state.note_outcome(dial_id, stack, DialResult::TimedOut);
            });
        });
    }

    fn choose_stack(&self, state: &State) -> NamedStack {
        let primary = &self.parts.primary;
        let Some(fallback) = &self.parts.fallback else {
            return primary.clone();
        };
        // While both fail they take turns, so a relay that comes back is found on either.
        let has_its_turn = state.consecutive_primary_failures >= PRIMARY_FAILURES_BEFORE_FALLBACK
            && state.last_dial_stack != Some(fallback.stack.name);
        let uses_fallback =
            (fallback.is_preferred)() || self.parts.clock.now() < state.fallback_held_until || has_its_turn;
        if uses_fallback {
            fallback.stack.clone()
        } else {
            primary.clone()
        }
    }

    fn note_dial_failed(&self, state: &mut State, stack: &'static str) {
        if stack == self.parts.primary.name {
            state.consecutive_primary_failures += 1;
        }
    }

    /// Stays with the fallback for a while once it opened where the first stack had failed.
    fn note_dial_opened(&self, state: &mut State, stack: &'static str, now: i64) {
        let failures = state.consecutive_primary_failures;
        if let Some(fallback) = &self.parts.fallback
            && stack == fallback.stack.name
            && failures >= PRIMARY_FAILURES_BEFORE_FALLBACK
            && !(fallback.is_preferred)()
        {
            state.fallback_held_until = now + FALLBACK_HOLD_MS;
            self.warn(&format!(
                "{} failed {failures} dials in a row and {stack} opened; dialing via {stack} for the next {} min",
                self.parts.primary.name,
                FALLBACK_HOLD_MS / 60_000
            ));
        }
        state.consecutive_primary_failures = 0;
    }
}
