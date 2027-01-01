//! The secure session with one connected phone.
//!
//! The desktop starts every handshake, and starts one again every two minutes. What the two sides say
//! after it goes over the keys it made.
//!
//! The transport tells from any thread. What it says waits in one queue, in order, and the session reads
//! that queue on its own thread. The original hears it in the middle of a call instead, so a call here that
//! can end the connection reads the queue up to that point before it goes on ([`BridgeSession::catch_up`]).

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::poll_fn;
use kangentic_activity_tracking::{TimerId, Timers};
use kangentic_mobile_bridge_relay::report::{BridgeReport, BridgeReports, Failure};
use kangentic_mobile_bridge_relay::transport::relay_client::{RedialOptions, RelayClient};
use kangentic_protocol::capabilities::verbs::CapabilitySet;
use kangentic_protocol::crypto::CryptoError;
use kangentic_protocol::crypto::handshake::{
    Handshake, SessionHandshakeOptions, create_session_handshake,
};
use kangentic_protocol::crypto::primitives::X25519KeyPair;
use kangentic_protocol::crypto::random::RandomSource;
use kangentic_protocol::crypto::secretstream::{
    FrameTag, SecretstreamPair, derive_secretstream_pair,
};
use kangentic_protocol::transport::{Transport, TransportError, TransportState, Unsubscribe};
use kangentic_protocol::version::PROTOCOL_VERSION;
use kangentic_protocol::wire::framing::{DecodeError, EncodeError, decode_message, encode_message};
use kangentic_protocol::wire::messages::{BridgeMessage, CapabilityErrorCode, ReceivedEvent};
use kangentic_protocol::wire::session_frame::{
    SessionFrameKind, unwrap_session_frame, wrap_session_frame,
};
use kangentic_shared_types::MobileDeviceConnectionState;
use kangentic_workflows::agent::agent_app::Background;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::forced_redial_reason::ForcedRedialReason;

const REHANDSHAKE_INTERVAL: Duration = Duration::from_secs(2 * 60);
/// How often the relay pings every socket it holds.
const RELAY_PING_INTERVAL_MS: i64 = 30 * 1000;
/// A parked socket that heard no ping for this long is dead: two missed rounds and a margin.
const RELAY_PING_SILENCE_LIMIT_MS: i64 = 2 * RELAY_PING_INTERVAL_MS + 15 * 1000;
const RELAY_PING_CHECK_INTERVAL_MS: u32 = 15 * 1000;
/// After a reply that could not be read. Only that starts it, so a flood of bad frames is not answered
/// with a message each.
const HANDSHAKE_RETRY: Duration = Duration::from_secs(3);
/// How long the phone has to answer before a probe counts as failed.
const PEER_PRESENCE_TIMEOUT: Duration = Duration::from_secs(5);
/// Two, so that one slow answer does not show a phone as offline.
const PEER_PRESENCE_FAILURES_BEFORE_ABSENT: u32 = 2;
/// How long the last verdict still shows while the connection comes back.
const RECONNECT_GRACE: Duration = Duration::from_secs(2);
/// How long messages wait for new keys: the whole time a phone has to answer.
const REKEY_HOLD_MAX: Duration = Duration::from_secs(10);
const REKEY_HOLD_MAX_BYTES: usize = 8 * 1024 * 1024;
/// With this many unanswered, no further handshake starts, so every reply belongs to one still held.
const MAX_OUTSTANDING_HANDSHAKES: usize = 8;

/// The text of a response that took the place of one too long to send.
const RESPONSE_TOO_LARGE_ERROR: &str = "Response too large to send";

/// The answer in place of one that is too long. Its code lets the phone tell it apart from a
/// target that is gone.
#[must_use]
pub fn response_too_large_refusal(request_id: &str) -> BridgeMessage {
    BridgeMessage::CapabilityResponse {
        request_id: request_id.to_owned(),
        ok: false,
        payload: None,
        error: Some(RESPONSE_TOO_LARGE_ERROR.to_owned()),
        code: Some(CapabilityErrorCode::ResponseTooLarge.into()),
    }
}

/// The connection of one phone, as the session uses it.
pub trait SessionTransport: Transport {
    /// The random id of the last dial, which the relay's own log has too.
    fn current_dial_id(&self) -> Option<String>;
    /// How long ago the relay pinged the open socket. `None` when that cannot be known.
    fn relay_ping_age_ms(&self) -> Option<i64>;
    /// The bytes that wait to go out. Not the ones under way: the system takes megabytes at once.
    fn buffered_amount(&self) -> usize;
    /// Gives up the socket and dials again. The reason is for the log.
    fn redial(&self, reason: &str);
}

impl SessionTransport for RelayClient {
    fn current_dial_id(&self) -> Option<String> {
        Self::current_dial_id(self)
    }

    fn relay_ping_age_ms(&self) -> Option<i64> {
        Self::relay_ping_age_ms(self)
    }

    fn buffered_amount(&self) -> usize {
        Self::buffered_amount(self)
    }

    fn redial(&self, reason: &str) {
        self.redial_now(RedialOptions {
            force: true,
            reason: Some(reason),
        });
    }
}

/// Why messages that waited for new keys went out. Only `Established` seals them with the new ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RekeyHoldReleaseReason {
    Established,
    Deadline,
    Overflow,
    ReadFailed,
    SendFailed,
    Dispose,
}

impl RekeyHoldReleaseReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Established => "established",
            Self::Deadline => "deadline",
            Self::Overflow => "overflow",
            Self::ReadFailed => "read-failed",
            Self::SendFailed => "send-failed",
            Self::Dispose => "dispose",
        }
    }
}

/// What a session tells its owner.
#[derive(Debug, Clone, PartialEq)]
pub enum SessionEvent {
    TransportState(TransportState),
    /// [`BridgeSession::connection_state`] may answer something else now.
    ConnectionState,
    Established,
    /// With what was wrong.
    HandshakeFailed(String),
    /// A frame nobody could read, with what was wrong.
    FrameRejected(String),
    Message(BridgeMessage<ReceivedEvent>),
    /// A newer phone asked for something this desktop does not know. It was answered already.
    UnsupportedVerb {
        request_id: String,
        verb: String,
    },
    /// The phone just went, most often without a word. What it subscribed to ends with it.
    PeerAbsent,
    /// The phone said goodbye, which it only does to unpair.
    RemoteClosed,
    ForcedRedial(ForcedRedialReason),
    RekeyHoldReleased {
        frames: usize,
        held_ms: f64,
        reason: RekeyHoldReleaseReason,
    },
}

/// What [`BridgeSession::resume_from_sleep`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResumeOutcome {
    Redialed,
    Probed,
    Skipped,
}

/// Why a message did not leave.
#[derive(Debug, thiserror::Error)]
pub enum SendError {
    #[error("BridgeSession is not established yet")]
    NotEstablished,
    /// Too long for one frame. Nothing was sealed, so a shorter answer still can go out.
    #[error(transparent)]
    Encode(#[from] EncodeError),
    #[error(transparent)]
    Crypto(#[from] CryptoError),
    #[error(transparent)]
    Transport(TransportError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PeerPresence {
    Unknown,
    Present,
    Absent,
}

/// What the transport told, until the session's thread reads it.
enum Arrival {
    Frame(Vec<u8>),
    State(TransportState),
}

struct HeldFrame {
    plaintext: Vec<u8>,
    tag: FrameTag,
}

/// Messages that wait while new keys are agreed.
///
/// The phone changes to the new keys when it answers, and drops what it cannot open. A message sealed with
/// the old keys in between would be lost.
struct RekeyHold {
    frames: Vec<HeldFrame>,
    bytes: usize,
    started_at: f64,
    deadline: TimerId,
}

struct State {
    transport: TransportState,
    /// Handshakes sent and not answered, oldest first.
    outstanding: Vec<(u64, Handshake)>,
    streams: Option<SecretstreamPair>,
    peer: PeerPresence,
    failed_probes: u32,
    /// Whether the phone sent anything on this connection. Until then the relay keeps what is sent and
    /// gives it all to the phone when it comes, so a second handshake would only cost the phone another
    /// change of keys.
    peer_seen: bool,
    /// Whether anything arrived since the probe began. Then the socket works, whatever else is wrong.
    inbound_since_probe: bool,
    /// Whether the two-minute timer began the probe.
    probe_opened_by_rekey: bool,
    initiations_sent: u64,
    hold: Option<RekeyHold>,
    /// When the pings were last looked at.
    pings_checked_at: f64,
    /// What shows while [`reconnect_grace`](Self::reconnect_grace) runs.
    held_state: MobileDeviceConnectionState,
    rehandshake: Option<TimerId>,
    handshake_retry: Option<TimerId>,
    presence: Option<TimerId>,
    ping_watchdog: Option<TimerId>,
    reconnect_grace: Option<TimerId>,
    disposed: bool,
    /// Ends the two listeners. Empty before the start and after the end.
    listening: Vec<Unsubscribe>,
}

type SessionListener = Rc<dyn Fn(&Rc<BridgeSession>, SessionEvent)>;

/// What a session is made with.
pub struct BridgeSessionParts {
    pub device_id: String,
    /// This computer's own key.
    pub static_key_pair: X25519KeyPair,
    /// The phone's.
    pub remote_static_public_key: [u8; 32],
    pub capabilities: CapabilitySet,
    pub transport: Arc<dyn SessionTransport>,
    pub on_event: SessionListener,
    pub timers: Rc<Timers>,
    pub background: Rc<dyn Background>,
    pub random: Arc<dyn RandomSource>,
    pub reports: Arc<dyn BridgeReports>,
}

/// One phone's session.
pub struct BridgeSession {
    device_id: String,
    static_key_pair: X25519KeyPair,
    remote_static_public_key: [u8; 32],
    capabilities: RefCell<CapabilitySet>,
    transport: Arc<dyn SessionTransport>,
    on_event: SessionListener,
    timers: Rc<Timers>,
    background: Rc<dyn Background>,
    random: Arc<dyn RandomSource>,
    reports: Arc<dyn BridgeReports>,
    state: RefCell<State>,
    arrivals: Rc<RefCell<UnboundedReceiver<Arrival>>>,
    /// Taken at the start.
    arrive: Cell<Option<UnboundedSender<Arrival>>>,
    this: Weak<Self>,
}

impl BridgeSession {
    /// A session that does nothing before [`start`](Self::start). It lives on the thread `timers` and
    /// `background` run on.
    #[must_use]
    pub fn new(parts: BridgeSessionParts) -> Rc<Self> {
        let (arrive, arrivals) = unbounded_channel();
        let state = State {
            transport: parts.transport.state(),
            outstanding: Vec::new(),
            streams: None,
            peer: PeerPresence::Unknown,
            failed_probes: 0,
            peer_seen: false,
            inbound_since_probe: false,
            probe_opened_by_rekey: false,
            initiations_sent: 0,
            hold: None,
            pings_checked_at: 0.0,
            held_state: MobileDeviceConnectionState::Connected,
            rehandshake: None,
            handshake_retry: None,
            presence: None,
            ping_watchdog: None,
            reconnect_grace: None,
            disposed: false,
            listening: Vec::new(),
        };
        Rc::new_cyclic(|this| Self {
            device_id: parts.device_id,
            static_key_pair: parts.static_key_pair,
            remote_static_public_key: parts.remote_static_public_key,
            capabilities: RefCell::new(parts.capabilities),
            transport: parts.transport,
            on_event: parts.on_event,
            timers: parts.timers,
            background: parts.background,
            random: parts.random,
            reports: parts.reports,
            state: RefCell::new(state),
            arrivals: Rc::new(RefCell::new(arrivals)),
            arrive: Cell::new(Some(arrive)),
            this: Weak::clone(this),
        })
    }

    #[must_use]
    pub fn device_id(&self) -> &str {
        &self.device_id
    }

    /// What this phone may do right now.
    #[must_use]
    pub fn capabilities(&self) -> CapabilitySet {
        self.capabilities.borrow().clone()
    }

    pub fn set_capabilities(&self, capabilities: CapabilitySet) {
        *self.capabilities.borrow_mut() = capabilities;
    }

    #[must_use]
    pub fn is_established(&self) -> bool {
        self.state.borrow().streams.is_some()
    }

    #[must_use]
    pub fn transport_state(&self) -> TransportState {
        self.state.borrow().transport
    }

    /// The relay's name for this connection, for a report's tag. `None` before the first dial.
    #[must_use]
    pub fn relay_dial_id(&self) -> Option<String> {
        self.transport.current_dial_id()
    }

    /// The link to the relay, for the status of them all. A short reconnect still counts as connected.
    #[must_use]
    pub fn relay_link_state(&self) -> TransportState {
        let state = self.state.borrow();
        if state.reconnect_grace.is_some() {
            return TransportState::Connected;
        }
        state.transport
    }

    /// What the phone's row in the settings shows: the connection, and whether the phone is on it. The
    /// socket alone is up whenever the relay is, with the phone switched off too.
    #[must_use]
    pub fn connection_state(&self) -> MobileDeviceConnectionState {
        let state = self.state.borrow();
        if state.reconnect_grace.is_some() {
            return state.held_state;
        }
        match state.transport {
            TransportState::Idle => MobileDeviceConnectionState::Idle,
            TransportState::Connecting => MobileDeviceConnectionState::Connecting,
            TransportState::Reconnecting => MobileDeviceConnectionState::Reconnecting,
            TransportState::Closed => MobileDeviceConnectionState::Closed,
            TransportState::Connected => match state.peer {
                PeerPresence::Present if state.streams.is_some() => {
                    MobileDeviceConnectionState::Connected
                }
                // A phone that went without a word leaves the old keys behind, so they say nothing here.
                PeerPresence::Absent => MobileDeviceConnectionState::Offline,
                _ => MobileDeviceConnectionState::Connecting,
            },
        }
    }

    /// The bytes the socket did not take yet. More than none beside a slow request means it is stuck.
    #[must_use]
    pub fn transport_buffered_bytes(&self) -> usize {
        self.transport.buffered_amount()
    }

    fn emit(&self, event: SessionEvent) {
        if let Some(this) = self.this.upgrade() {
            (self.on_event)(&this, event);
        }
    }

    /// Sets a timer that calls back while the session lives.
    fn after(&self, delay: Duration, callback: impl FnOnce(&Self) + 'static) -> TimerId {
        let this = Weak::clone(&self.this);
        self.timers.after(delay, move || {
            if let Some(this) = this.upgrade() {
                callback(&this);
            }
        })
    }

    fn every(&self, period: Duration, callback: impl Fn(&Self) + 'static) -> TimerId {
        let this = Weak::clone(&self.this);
        self.timers.every(period, move || {
            if let Some(this) = this.upgrade() {
                callback(&this);
            }
        })
    }

    /// Stops the timer in one of the state's slots.
    fn clear(&self, slot: impl FnOnce(&mut State) -> &mut Option<TimerId>) {
        let timer = slot(&mut self.state.borrow_mut()).take();
        if let Some(timer) = timer {
            self.timers.clear(timer);
        }
    }

    /// Listens to the transport, and starts the first handshake if it is connected. A second call does
    /// nothing.
    pub fn start(&self) {
        let Some(arrive) = self.arrive.take() else {
            return;
        };
        let frames = arrive.clone();
        // Neither can fail while the session listens. After that nobody wants to know.
        let on_frame = self.transport.on_frame(Box::new(move |frame| {
            // It fails only once the session is gone.
            let _ = frames.send(Arrival::Frame(frame.to_vec()));
        }));
        let on_state = self.transport.on_state_change(Box::new(move |state| {
            let _ = arrive.send(Arrival::State(state));
        }));
        {
            let mut state = self.state.borrow_mut();
            state.transport = self.transport.state();
            state.listening = vec![on_frame, on_state];
        }

        let this = Weak::clone(&self.this);
        let arrivals = Rc::clone(&self.arrivals);
        let listen = async move {
            while let Some(arrival) =
                poll_fn(|context| arrivals.borrow_mut().poll_recv(context)).await
            {
                let Some(this) = this.upgrade() else {
                    return;
                };
                this.on_arrival(arrival);
            }
        };
        self.background.spawn(listen.boxed_local());

        if self.transport_state() == TransportState::Connected {
            self.arm_ping_watchdog();
            self.begin_handshake(false);
        }
    }

    fn on_arrival(&self, arrival: Arrival) {
        match arrival {
            Arrival::Frame(frame) => self.on_frame(&frame),
            Arrival::State(state) => self.on_transport_state(state),
        }
    }

    /// After a call that can end the connection: reads what arrived until the session knows the state the
    /// transport is in. The original hears of it before that call returns.
    pub(crate) fn catch_up(&self) {
        while self.transport_state() != self.transport.state() {
            let arrival = self.arrivals.borrow_mut().try_recv();
            let Ok(arrival) = arrival else {
                return;
            };
            self.on_arrival(arrival);
        }
    }

    fn send_frame(&self, kind: SessionFrameKind, payload: &[u8]) -> Result<usize, TransportError> {
        let frame = wrap_session_frame(kind, payload);
        let sent = self.transport.send(&frame);
        self.catch_up();
        sent.map(|()| frame.len())
    }

    fn on_transport_state(&self, next: TransportState) {
        let connected = next == TransportState::Connected;
        let held = {
            let mut state = self.state.borrow_mut();
            if state.disposed {
                return;
            }
            state.transport = next;
            if connected {
                // A new socket knows nothing yet. The hold stays, because the handshake belongs to the
                // gap it covers.
                state.failed_probes = 0;
                state.peer_seen = false;
            }
            state.peer
        };
        match held {
            _ if connected => self.arm_ping_watchdog(),
            PeerPresence::Unknown => {}
            PeerPresence::Present => {
                self.arm_reconnect_grace(MobileDeviceConnectionState::Connected)
            }
            PeerPresence::Absent => self.arm_reconnect_grace(MobileDeviceConnectionState::Offline),
        }
        self.emit(SessionEvent::TransportState(next));
        self.emit(SessionEvent::ConnectionState);
        if connected {
            self.begin_handshake(false);
            return;
        }
        // The relay ended the phone's socket too, so the phone forgot its keys. The next connection starts
        // over.
        let hold = {
            let mut state = self.state.borrow_mut();
            state.streams = None;
            state.outstanding.clear();
            state.hold.take()
        };
        if let Some(hold) = hold {
            self.timers.clear(hold.deadline);
        }
        self.clear(|state| &mut state.handshake_retry);
        self.clear(|state| &mut state.presence);
        self.clear(|state| &mut state.ping_watchdog);
    }

    fn arm_ping_watchdog(&self) {
        self.clear(|state| &mut state.ping_watchdog);
        let period = Duration::from_millis(RELAY_PING_CHECK_INTERVAL_MS.into());
        let watchdog = self.every(period, Self::check_parked_relay_pings);
        let mut state = self.state.borrow_mut();
        state.pings_checked_at = self.timers.now_ms();
        state.ping_watchdog = Some(watchdog);
    }

    /// Whether a parked socket is still alive. No phone answers on it, so only the relay's pings can tell.
    fn check_parked_relay_pings(&self) {
        let now = self.timers.now_ms();
        let since_last_check = {
            let mut state = self.state.borrow_mut();
            let since_last_check = now - state.pings_checked_at;
            state.pings_checked_at = now;
            if state.disposed || state.peer_seen || state.transport != TransportState::Connected {
                return;
            }
            since_last_check
        };
        // The computer slept, or the thread was held up. Pings that wait are read before anything is judged.
        if since_last_check > f64::from(2 * RELAY_PING_CHECK_INTERVAL_MS) {
            return;
        }
        let age = self.transport.relay_ping_age_ms();
        if age.is_some_and(|age| age > RELAY_PING_SILENCE_LIMIT_MS) {
            self.force_redial(ForcedRedialReason::ParkedPingSilent);
        }
    }

    fn force_redial(&self, reason: ForcedRedialReason) {
        self.emit(SessionEvent::ForcedRedial(reason));
        self.redial_transport(reason.description());
    }

    /// Shows the last verdict a little longer. A hold that runs keeps its verdict and its end.
    fn arm_reconnect_grace(&self, held: MobileDeviceConnectionState) {
        if self.state.borrow().reconnect_grace.is_some() {
            return;
        }
        let grace = self.after(RECONNECT_GRACE, |this| {
            let disposed = {
                let mut state = this.state.borrow_mut();
                state.reconnect_grace = None;
                state.disposed
            };
            if !disposed {
                this.emit(SessionEvent::ConnectionState);
            }
        });
        let mut state = self.state.borrow_mut();
        state.held_state = held;
        state.reconnect_grace = Some(grace);
    }

    /// Starts a handshake, which is also the question whether the phone is there.
    ///
    /// `replace_outstanding` sends one beside one the phone did not answer. Only the two-minute timer does.
    /// Answers whether it went out.
    fn begin_handshake(&self, replace_outstanding: bool) -> bool {
        {
            let state = self.state.borrow();
            if state.disposed || state.transport != TransportState::Connected {
                return false;
            }
            if !state.outstanding.is_empty() && !replace_outstanding && !state.peer_seen {
                return false;
            }
            if state.outstanding.len() >= MAX_OUTSTANDING_HANDSHAKES {
                return false;
            }
        }
        self.clear(|state| &mut state.handshake_retry);
        let options = SessionHandshakeOptions {
            initiator: true,
            local_static: &self.static_key_pair,
            remote_static: &self.remote_static_public_key,
            protocol_version: PROTOCOL_VERSION,
        };
        let started = create_session_handshake(&options, Arc::clone(&self.random)).and_then(
            |mut handshake| {
                let message = handshake.write_message(&[])?;
                Ok((handshake, message))
            },
        );
        let (handshake, message) = match started {
            Ok(started) => started,
            Err(error) => {
                tracing::warn!(%error, "[mobile-bridge] a handshake could not start");
                return false;
            }
        };
        let (number, is_rekey) = {
            let mut state = self.state.borrow_mut();
            state.initiations_sent += 1;
            let number = state.initiations_sent;
            state.outstanding.push((number, handshake));
            if state.presence.is_none() {
                state.inbound_since_probe = false;
                state.probe_opened_by_rekey = replace_outstanding;
            }
            (number, state.streams.is_some())
        };
        self.arm_presence_timer();
        let opened_hold = is_rekey && self.start_rekey_hold();
        if let Err(error) = self.send_frame(SessionFrameKind::Handshake, &message) {
            // It never left, so it must not read a later reply and fail.
            self.state
                .borrow_mut()
                .outstanding
                .retain(|(outstanding, _)| *outstanding != number);
            if opened_hold {
                self.release_rekey_hold(RekeyHoldReleaseReason::SendFailed);
            }
            // The connection just ended on the relay's thread. The original sees that before it sends, and sends nothing.
            tracing::debug!(%error, "[mobile-bridge] a handshake did not leave");
            return false;
        }
        if !self.state.borrow().disposed {
            self.arm_rehandshake_timer();
        }
        true
    }

    /// Starts the time the phone has to answer. One that runs is not started again: with a retry every
    /// three seconds the verdict would never come.
    fn arm_presence_timer(&self) {
        if self.state.borrow().presence.is_some() {
            return;
        }
        let presence = self.after(PEER_PRESENCE_TIMEOUT, |this| {
            this.state.borrow_mut().presence = None;
            this.on_presence_probe_timeout();
        });
        self.state.borrow_mut().presence = Some(presence);
    }

    fn on_presence_probe_timeout(&self) {
        let is_spent = {
            let mut state = self.state.borrow_mut();
            if state.disposed || state.transport != TransportState::Connected {
                return;
            }
            state.failed_probes += 1;
            state.failed_probes >= PEER_PRESENCE_FAILURES_BEFORE_ABSENT
        };
        if is_spent {
            self.mark_peer_absent();
            self.redial_if_socket_provably_dead();
            return;
        }
        // First the time, then the handshake, which does not always go out and would not start the time then.
        self.arm_presence_timer();
        self.begin_handshake(false);
    }

    /// Nobody answered in the whole time. That is only the socket's fault when nothing at all arrived, and
    /// the phone was on it before or nothing else can judge it. Otherwise the phone is just away.
    fn redial_if_socket_provably_dead(&self) {
        let reason = {
            let state = self.state.borrow();
            if state.inbound_since_probe || state.transport != TransportState::Connected {
                return;
            }
            match (state.peer_seen, state.probe_opened_by_rekey) {
                (true, _) => ForcedRedialReason::PairedSilent,
                (false, true) => ForcedRedialReason::ParkedStale,
                (false, false) => return,
            }
        };
        self.force_redial(reason);
    }

    /// Gives up the socket and dials again, for a caller that knows it is dead.
    pub fn redial_transport(&self, reason: &str) {
        if self.state.borrow().disposed {
            return;
        }
        self.transport.redial(reason);
        self.catch_up();
    }

    /// The computer woke up. A session with no phone dials again at once. One with a phone asks first,
    /// because the socket survives a short sleep, and a new one costs the phone a reconnect.
    pub fn resume_from_sleep(&self, reason: &str) -> ResumeOutcome {
        let (disposed, peer) = {
            let state = self.state.borrow();
            (state.disposed, state.peer)
        };
        if disposed {
            return ResumeOutcome::Skipped;
        }
        if peer == PeerPresence::Present {
            return if self.probe_presence_now() {
                ResumeOutcome::Probed
            } else {
                ResumeOutcome::Skipped
            };
        }
        self.redial_transport(reason);
        ResumeOutcome::Redialed
    }

    /// Asks whether the phone is there, for a caller with a hint. Answers whether the question went out.
    pub fn probe_presence_now(&self) -> bool {
        self.begin_handshake(false)
    }

    /// A message only the phone could have sealed proves that it is there.
    fn note_peer_present(&self) {
        let changed = {
            let mut state = self.state.borrow_mut();
            state.failed_probes = 0;
            let changed = state.peer != PeerPresence::Present;
            state.peer = PeerPresence::Present;
            changed
        };
        if changed {
            self.emit(SessionEvent::ConnectionState);
        }
    }

    fn mark_peer_absent(&self) {
        let changed = {
            let mut state = self.state.borrow_mut();
            let changed = state.peer != PeerPresence::Absent;
            state.peer = PeerPresence::Absent;
            state.failed_probes = PEER_PRESENCE_FAILURES_BEFORE_ABSENT;
            changed
        };
        self.clear(|state| &mut state.reconnect_grace);
        if changed {
            self.emit(SessionEvent::PeerAbsent);
            self.emit(SessionEvent::ConnectionState);
        }
    }

    /// Lets messages wait from now on. Answers whether this call began it. One that runs keeps its end, so
    /// no message waits longer than [`REKEY_HOLD_MAX`].
    fn start_rekey_hold(&self) -> bool {
        if self.state.borrow().hold.is_some() {
            return false;
        }
        let deadline = self.after(REKEY_HOLD_MAX, |this| {
            this.release_rekey_hold(RekeyHoldReleaseReason::Deadline);
        });
        self.state.borrow_mut().hold = Some(RekeyHold {
            frames: Vec::new(),
            bytes: 0,
            started_at: self.timers.now_ms(),
            deadline,
        });
        true
    }

    /// Seals what waited with the keys of this moment, and sends it. After a handshake that failed those are
    /// the old keys, which are the right ones unless the phone's answer is only late.
    fn release_rekey_hold(&self, reason: RekeyHoldReleaseReason) {
        let Some(hold) = self.state.borrow_mut().hold.take() else {
            return;
        };
        self.timers.clear(hold.deadline);
        if !hold.frames.is_empty() {
            self.emit(SessionEvent::RekeyHoldReleased {
                frames: hold.frames.len(),
                held_ms: self.timers.now_ms() - hold.started_at,
                reason,
            });
        }
        if self.transport_state() != TransportState::Connected {
            return;
        }
        for HeldFrame { plaintext, tag } in hold.frames {
            // The socket can drop on the way, and takes the keys with it.
            if self.seal_and_send(&plaintext, tag).is_err() {
                return;
            }
        }
    }

    fn seal_and_send(&self, plaintext: &[u8], tag: FrameTag) -> Result<usize, SendError> {
        let sealed = match &mut self.state.borrow_mut().streams {
            Some(streams) => streams.send.seal(plaintext, tag)?,
            None => return Err(SendError::NotEstablished),
        };
        self.send_frame(SessionFrameKind::Application, &sealed)
            .map_err(SendError::Transport)
    }

    fn arm_rehandshake_timer(&self) {
        self.clear(|state| &mut state.rehandshake);
        let rehandshake = self.every(REHANDSHAKE_INTERVAL, Self::on_rehandshake_tick);
        self.state.borrow_mut().rehandshake = Some(rehandshake);
    }

    /// New keys, or another try. A parked socket whose pings can be read gets neither: its handshake waits
    /// at the relay already, and the pings tell whether it lives.
    fn on_rehandshake_tick(&self) {
        let is_parked = {
            let state = self.state.borrow();
            !state.peer_seen && !state.outstanding.is_empty()
        };
        if is_parked && self.transport.relay_ping_age_ms().is_some() {
            return;
        }
        self.begin_handshake(true);
    }

    fn schedule_handshake_retry(&self) {
        {
            let state = self.state.borrow();
            if state.disposed || state.handshake_retry.is_some() || state.streams.is_some() {
                return;
            }
        }
        let retry = self.after(HANDSHAKE_RETRY, |this| {
            this.state.borrow_mut().handshake_retry = None;
            this.begin_handshake(false);
        });
        self.state.borrow_mut().handshake_retry = Some(retry);
    }

    fn on_frame(&self, frame: &[u8]) {
        {
            let mut state = self.state.borrow_mut();
            if state.disposed {
                return;
            }
            // Even a broken frame proves that somebody is on the other end.
            state.peer_seen = true;
            state.inbound_since_probe = true;
        }
        self.clear(|state| &mut state.ping_watchdog);
        match unwrap_session_frame(frame) {
            Ok((SessionFrameKind::Handshake, payload)) => self.on_handshake_frame(payload),
            Ok((SessionFrameKind::Application, payload)) => self.on_application_frame(payload),
            Err(error) => self.emit(SessionEvent::FrameRejected(error.to_string())),
        }
    }

    /// Finds the handshake a reply belongs to, oldest first.
    ///
    /// The phone answers every handshake in order. Reading a reply with the wrong one uses that one up, so
    /// the newest first would spoil the one whose reply is still to come.
    fn chaining_key_of(&self, reply: &[u8]) -> Result<[u8; 32], String> {
        let mut state = self.state.borrow_mut();
        let mut last_error = None;
        while !state.outstanding.is_empty() {
            let (_, mut handshake) = state.outstanding.remove(0);
            match handshake.read_message(reply) {
                Ok(_) => match handshake.take_finished() {
                    Some(finished) => return Ok(finished.chaining_key),
                    None => {
                        last_error = Some(
                            "KK handshake did not complete after the expected two messages"
                                .to_owned(),
                        );
                    }
                },
                Err(error) => last_error = Some(error.to_string()),
            }
        }
        Err(last_error.unwrap_or_default())
    }

    fn on_handshake_frame(&self, reply: &[u8]) {
        if self.state.borrow().outstanding.is_empty() {
            let error = "Received a handshake frame with no handshake in progress".to_owned();
            self.emit(SessionEvent::HandshakeFailed(error));
            return;
        }
        let chaining_key = match self.chaining_key_of(reply) {
            Ok(chaining_key) => chaining_key,
            Err(error) => {
                self.release_rekey_hold(RekeyHoldReleaseReason::ReadFailed);
                self.emit(SessionEvent::HandshakeFailed(error));
                self.schedule_handshake_retry();
                return;
            }
        };
        let is_last = {
            let mut state = self.state.borrow_mut();
            state.streams = Some(derive_secretstream_pair(&chaining_key, true));
            state.outstanding.is_empty()
        };
        // With another handshake under way the phone changed its keys once more, so what waits waits on.
        if is_last {
            self.release_rekey_hold(RekeyHoldReleaseReason::Established);
            // Sending that much can make the client dial again, and then these keys are gone.
            if !self.is_established() {
                return;
            }
        }
        self.clear(|state| &mut state.handshake_retry);
        if self.state.borrow().outstanding.is_empty() {
            self.arm_rehandshake_timer();
        }
        self.clear(|state| &mut state.presence);
        {
            let mut state = self.state.borrow_mut();
            state.failed_probes = 0;
            state.peer = PeerPresence::Present;
        }
        self.clear(|state| &mut state.reconnect_grace);
        self.emit(SessionEvent::Established);
        self.emit(SessionEvent::ConnectionState);
    }

    fn on_application_frame(&self, payload: &[u8]) {
        let opened = match &mut self.state.borrow_mut().streams {
            Some(streams) => streams.receive.open(payload),
            // It raced a reconnect.
            None => return,
        };
        let (tag, plaintext) = match opened {
            Ok(opened) => opened,
            Err(error) => {
                self.emit(SessionEvent::FrameRejected(error.to_string()));
                return;
            }
        };
        if tag == FrameTag::Final {
            // The keys stay: the way out does not depend on the phone's goodbye.
            self.mark_peer_absent();
            self.emit(SessionEvent::RemoteClosed);
            return;
        }
        self.note_peer_present();
        match decode_message(&plaintext) {
            Ok(message) => self.emit(SessionEvent::Message(message)),
            Err(DecodeError::UnsupportedVerb { request_id, verb }) => {
                self.refuse_unsupported_verb(request_id, verb);
            }
            Err(error) => {
                // The phone sealed it, so it is a message one of the two builds got wrong.
                self.reports
                    .report(BridgeReport::at("decode", failure_of_decode(&error)));
                self.emit(SessionEvent::FrameRejected(error.to_string()));
            }
        }
    }

    /// Answers a newer phone, which would wait for nothing otherwise. The name of the verb is all that is
    /// read of the request.
    fn refuse_unsupported_verb(&self, request_id: String, verb: String) {
        let refusal: BridgeMessage = BridgeMessage::CapabilityResponse {
            request_id: request_id.clone(),
            ok: false,
            payload: None,
            error: Some(format!("Unsupported verb: {verb}")),
            code: Some(CapabilityErrorCode::UnsupportedVerb.into()),
        };
        // The phone has its own limit for a refusal that does not leave.
        if let Err(error) = self.send_message(&refusal) {
            tracing::debug!(%error, "[mobile-bridge] a refusal did not leave");
        }
        self.emit(SessionEvent::UnsupportedVerb { request_id, verb });
    }

    /// Sends a message, or lets it wait while new keys are agreed. Answers how long the frame was, or the
    /// message when it waits.
    ///
    /// # Errors
    /// When there are no keys yet, the message is too long, or the socket is gone.
    pub fn send_message(&self, message: &BridgeMessage) -> Result<usize, SendError> {
        if !self.is_established() {
            return Err(SendError::NotEstablished);
        }
        let encoded = encode_message(message)?;
        let length = encoded.len();
        let held = self.state.borrow_mut().hold.as_mut().map(|hold| {
            hold.bytes += length;
            hold.bytes >= REKEY_HOLD_MAX_BYTES
        });
        let Some(is_full) = held else {
            return self.seal_and_send(&encoded, FrameTag::Message);
        };
        self.hold_frame(encoded, FrameTag::Message);
        if is_full {
            self.release_rekey_hold(RekeyHoldReleaseReason::Overflow);
        }
        Ok(length)
    }

    /// Answers whether messages wait at all right now.
    fn hold_frame(&self, plaintext: Vec<u8>, tag: FrameTag) -> bool {
        match &mut self.state.borrow_mut().hold {
            Some(hold) => {
                hold.frames.push(HeldFrame { plaintext, tag });
                true
            }
            None => false,
        }
    }

    /// Tells the phone that it was removed. Nothing else sends this: the end of a session says nothing.
    ///
    /// It seals nothing it cannot send, because the phone counts the frames.
    pub fn send_goodbye(&self) {
        {
            let state = self.state.borrow();
            let is_connected = state.transport == TransportState::Connected;
            if state.disposed || state.streams.is_none() || !is_connected {
                return;
            }
        }
        if self.hold_frame(Vec::new(), FrameTag::Final) {
            return;
        }
        if let Err(error) = self.seal_and_send(&[], FrameTag::Final) {
            tracing::debug!(%error, "[mobile-bridge] a goodbye did not leave");
        }
    }

    /// Ends the session and its transport. What waits for new keys still goes out with the ones there are.
    pub fn dispose(&self) {
        if self.state.borrow().disposed {
            return;
        }
        self.release_rekey_hold(RekeyHoldReleaseReason::Dispose);
        let listening = {
            let mut state = self.state.borrow_mut();
            state.disposed = true;
            state.outstanding.clear();
            state.streams = None;
            std::mem::take(&mut state.listening)
        };
        self.clear(|state| &mut state.rehandshake);
        self.clear(|state| &mut state.handshake_retry);
        self.clear(|state| &mut state.presence);
        self.clear(|state| &mut state.reconnect_grace);
        self.clear(|state| &mut state.ping_watchdog);
        for stop in listening {
            stop();
        }
        self.arrive.take();
        self.transport.close();
        self.state.borrow_mut().transport = self.transport.state();
    }
}

/// The class the original's error has.
fn failure_of_decode(error: &DecodeError) -> Failure {
    let name = match error {
        DecodeError::Json(_) => "SyntaxError",
        _ => "Error",
    };
    Failure::named(name, &error.to_string())
}
