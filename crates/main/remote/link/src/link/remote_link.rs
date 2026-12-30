//! This computer's end of one host: a pty host transport whose pty host is on the other side of a connection.
//!
//! It dials, keeps dialing when the connection drops, and answers as a local pty host does. An agent on the
//! host outlives any connection, so a drop is a state and never an exit.
//!
//! After every handshake the link asks the host for a snapshot of what it holds. From that it tells an exit the
//! stream lost, binds each PTY to its id here again, and names the sessions that are gone and those nobody
//! here holds yet. A request whose answer a drop lost is asked again when that is safe, and fails at once when
//! it is not.
//!
//! [`Core`] is the state, with no input or output. [`RemoteLink`] holds it under a lock, runs the timers and the
//! connections, and hands out what the state brings, in order and with no lock held.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use bytes::Bytes;
use indexmap::{IndexMap, IndexSet};
use kangentic_shared_domain::js::{first_units, stringify};
use serde_json::{Map, Value, json};
use tokio::runtime::Handle;
use tokio::sync::oneshot;

use super::host_request_unanswered::{
    HOST_REQUEST_UNANSWERED_ERROR_NAME, UnansweredReason, host_request_unanswered_error,
};
use super::host_unreachable::HOST_UNREACHABLE_ERROR_NAME;
use super::repeat_safe_request::is_repeat_safe_request;
use super::{LINK_REQUEST_TIMEOUT, PortInput, RendererPort};
use crate::connection::{
    Answering, Awaited, Clock, Connect, Connection, ConnectionOwner, HandledErrors, Outbox,
    StreamEvent, drive, event, feed, run_to_end,
};
use crate::error::{RemoteError, YesNo};
use crate::json::text_of;
use crate::protocol::frame_codec::{
    FrameTooLargeError, MAX_FRAME_JSON_BYTES, MAX_FRAME_RAW_BYTES, frame_overflow_size,
};
use crate::protocol::host_reply_too_large::host_reply_too_large_error;
use crate::protocol::message_parts::{JOINS_PARTS_IDENTITY_KEY, MessagePartJoiner};
use crate::protocol::messages::{
    HelperMethod, HelperSessionRecord, HelperSnapshot, HelperToLinkMessage, LinkToHelperMessage,
    PortMessage, PtyCommand, PtyEvent, RemoteSessionRoute, ReplyOutcome, count, join_port_message,
    request_json, split_port_message,
};
use crate::protocol::resume_endpoint::{
    ConnectionId, EndpointLimits, EndpointOptions, Event, GapDirection, GapInfo, PeerHello,
    ProtocolRange, ResumeEndpoint, Role,
};

use crate::{Millis, lock, timer_delay};

/// The one renderer the helper knows. The link splits its output over the windows here.
const HELPER_RENDERER_ID: u64 = 1;
const LINK_PROTOCOL: ProtocolRange = ProtocolRange { min: 1, max: 1 };
/// Room a request leaves in its frame for what the codec adds.
const REQUEST_HEADROOM_BYTES: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteLinkState {
    Connecting,
    Connected,
    Reconnecting,
    Stopped,
}

impl RemoteLinkState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Connecting => "connecting",
            Self::Connected => "connected",
            Self::Reconnecting => "reconnecting",
            Self::Stopped => "stopped",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteLinkIdentity {
    pub install_id: String,
    /// One per start of the app, so the helper tells a restart from a reconnect.
    pub boot_id: String,
    pub label: String,
}

/// How long the link waits before it dials again. The wait doubles with each failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reconnect {
    pub initial_delay: Duration,
    pub max_delay: Duration,
}

impl Default for Reconnect {
    fn default() -> Self {
        Self {
            initial_delay: Duration::from_millis(250),
            max_delay: Duration::from_millis(10_000),
        }
    }
}

#[derive(Clone)]
pub struct RemoteLinkOptions {
    pub identity: RemoteLinkIdentity,
    pub connect: Connect,
    pub endpoint: EndpointLimits,
    pub reconnect: Reconnect,
    pub request_timeout: Duration,
    pub clock: Clock,
}

impl RemoteLinkOptions {
    #[must_use]
    pub fn new(identity: RemoteLinkIdentity, connect: Connect, clock: Clock) -> Self {
        Self {
            identity,
            connect,
            endpoint: EndpointLimits::default(),
            reconnect: Reconnect::default(),
            request_timeout: LINK_REQUEST_TIMEOUT,
            clock,
        }
    }
}

/// What a link tells its owner.
#[derive(Debug, Clone, PartialEq)]
pub enum LinkOutput {
    /// An event of the host's pty host, or an error the link handled itself.
    Event(PtyEvent),
    State {
        state: RemoteLinkState,
        /// Why, when it is a failure. A state can be told again with another reason.
        detail: Option<String>,
    },
    Gap(GapInfo),
    /// Sessions the host no longer holds.
    SessionsLost(Vec<String>),
    /// Sessions alive on the host that this link holds no PTY for.
    Adoptable(Vec<HelperSessionRecord>),
    Snapshot(HelperSnapshot),
    /// A line for the log.
    Log(String),
}

pub type LinkListener = Arc<dyn Fn(LinkOutput) + Send + Sync>;

/// What a request gave. `None` when the method gives nothing.
pub type Answer = Result<Option<Value>, RemoteError>;

/// Whether the host took a session back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejoined {
    pub session_id: String,
    pub rejoined: bool,
}

/// `isLinkDrop`: whether the failure is the link's, which is expected and never a defect.
#[must_use]
pub fn is_link_drop(error: &RemoteError) -> bool {
    [
        HOST_REQUEST_UNANSWERED_ERROR_NAME,
        HOST_UNREACHABLE_ERROR_NAME,
    ]
    .contains(&error.name.as_str())
}

/// `fromHelperReplyError`: the host's failure. A program of 0.68.0 or older reports a reply that is too large
/// as its codec's own error, which gets the name it has now.
#[must_use]
pub fn from_helper_reply_error(method: &str, error: RemoteError) -> RemoteError {
    let overflow = (error.name == "RangeError").then(|| frame_overflow_size(&error.message));
    match overflow.flatten() {
        Some(byte_count) => host_reply_too_large_error(method, byte_count),
        None => error,
    }
}

/// What to do with a request's answer.
enum After {
    Caller(Answering<Option<Value>>),
    Spawn {
        session: RemoteSessionRoute,
        caller: Answering<Option<Value>>,
    },
    Scrollback {
        helper_request_id: u64,
        route: ScrollbackRoute,
        caller: Answering<Option<Value>>,
    },
    /// The snapshot after the handshake with this number.
    Reconcile {
        attach: u64,
    },
    /// A PTY the host forgot the id of.
    Rebind,
    /// A session taken back for a caller, who hears whether the host took it.
    Rejoin {
        session: RemoteSessionRoute,
        caller: oneshot::Sender<bool>,
    },
}

struct PendingRequest {
    method: String,
    params: Value,
    raw: Bytes,
    timeout: Duration,
    /// Where the request ends in this side's stream, which says whether the host took it.
    end_offset: u64,
    /// The host had it before the last handshake, so its answer can be among what was lost.
    taken_before_attach: bool,
    saw_gap: bool,
    down_since: Option<Millis>,
    down_for: Millis,
    after: After,
    /// Its timer ends when this is dropped.
    _timer: oneshot::Sender<()>,
}

struct LinkSession {
    pty_id: u64,
    alive: bool,
}

#[derive(Clone, Copy)]
struct ScrollbackRoute {
    renderer_id: u64,
    request_id: u64,
}

struct RepairOwed {
    attach: u64,
    helper_restarted: bool,
}

/// What leaves the state, in order.
enum Effect {
    Tell(LinkOutput),
    Post(Arc<dyn RendererPort>, PortMessage),
    Answer(Answering<Option<Value>>, Answer),
    Rejoined(oneshot::Sender<bool>, bool),
}

/// A request's timer to start.
struct Timer {
    request_id: u64,
    after: Duration,
    answered: oneshot::Receiver<()>,
}

struct Core {
    endpoint: ResumeEndpoint,
    request_timeout: Duration,
    pending: BTreeMap<u64, PendingRequest>,
    sessions: IndexMap<String, LinkSession>,
    renderer_ports: HashMap<u64, Arc<dyn RendererPort>>,
    renderer_focus: IndexMap<u64, Vec<String>>,
    tapped: Vec<String>,
    scrollback_routes: HashMap<u64, ScrollbackRoute>,
    next_request_id: u64,
    next_scrollback_id: u64,
    attach_count: u64,
    helper_started_at: Option<String>,
    repair_owed: Option<RepairOwed>,
    state: RemoteLinkState,
    stopped: bool,
    ever_connected: bool,
    /// Ends the wait of the connect loop for the end of its connection.
    cycle_waiter: Option<oneshot::Sender<()>>,
    cycle_attached: bool,
    /// Ends its wait before the next dial.
    retry_wake: Option<oneshot::Sender<()>>,
    skip_next_backoff: bool,
    /// The connect loop is between the end of a round and its wait, so a redial has nothing to wake yet.
    round_over: bool,
    /// The connections being dropped are dropped on request, so their end has no reason to show.
    quiet_detach: bool,
    loop_generation: u64,
    handled_errors: HandledErrors,
    part_joiner: MessagePartJoiner,
    /// Answers whose requests are over. They are taken once the input that brought them is done, as a
    /// promise's `then` is.
    settled: VecDeque<(After, Answer)>,
    effects: Vec<Effect>,
    timers: Vec<Timer>,
}

impl Core {
    fn new(options: &RemoteLinkOptions) -> Self {
        let RemoteLinkIdentity {
            install_id,
            boot_id,
            label,
        } = &options.identity;
        let identity = Map::from_iter([
            ("installId".to_owned(), install_id.as_str().into()),
            ("bootId".to_owned(), boot_id.as_str().into()),
            ("label".to_owned(), label.as_str().into()),
            (JOINS_PARTS_IDENTITY_KEY.to_owned(), 1.into()),
        ]);
        Self {
            endpoint: ResumeEndpoint::new(EndpointOptions {
                role: Role::Link,
                protocol: LINK_PROTOCOL,
                identity,
                vets_peers: false,
                limits: options.endpoint,
            }),
            request_timeout: options.request_timeout,
            pending: BTreeMap::new(),
            sessions: IndexMap::new(),
            renderer_ports: HashMap::new(),
            renderer_focus: IndexMap::new(),
            tapped: Vec::new(),
            scrollback_routes: HashMap::new(),
            next_request_id: 1,
            next_scrollback_id: 1,
            attach_count: 0,
            helper_started_at: None,
            repair_owed: None,
            state: RemoteLinkState::Connecting,
            stopped: true,
            ever_connected: false,
            cycle_waiter: None,
            cycle_attached: false,
            retry_wake: None,
            skip_next_backoff: false,
            round_over: false,
            quiet_detach: false,
            loop_generation: 0,
            handled_errors: HandledErrors::default(),
            part_joiner: MessagePartJoiner::default(),
            settled: VecDeque::new(),
            effects: Vec::new(),
            timers: Vec::new(),
        }
    }

    fn tell(&mut self, output: LinkOutput) {
        self.effects.push(Effect::Tell(output));
    }

    fn log(&mut self, line: String) {
        self.tell(LinkOutput::Log(line));
    }

    fn report(&mut self, code: &'static str, error: &RemoteError) {
        if let Some(event) = self.handled_errors.event(code, error) {
            self.tell(LinkOutput::Event(event));
        }
    }

    /// Report an error, unless it is only the link's drop.
    fn report_defect(&mut self, code: &'static str, error: &RemoteError) {
        if !is_link_drop(error) {
            self.report(code, error);
        }
    }

    fn post_to(&mut self, renderer_id: u64, message: PortMessage) {
        if let Some(port) = self.renderer_ports.get(&renderer_id) {
            self.effects.push(Effect::Post(Arc::clone(port), message));
        }
    }

    /// Take everything an input brought about.
    fn finish(&mut self, now: Millis) {
        loop {
            self.take_events(now);
            let Some((after, answer)) = self.settled.pop_front() else {
                return;
            };
            self.settle(after, answer, now);
        }
    }

    fn take_events(&mut self, now: Millis) {
        while let Some(event) = self.endpoint.next_event(now) {
            match event {
                Event::Message { json, raw } => {
                    self.on_helper_message(json.unwrap_or_default(), &raw);
                }
                Event::Vet(_) => self.endpoint.answer_vet(None, now),
                Event::Attached { peer, .. } => self.on_attached(&peer, now),
                Event::Detached { reason, .. } => self.on_detached(reason, now),
                Event::Gap(gap) => {
                    if gap.direction == GapDirection::Incoming {
                        self.part_joiner.abandon();
                        // On the first connection every byte before it is a gap, and this link asked for none.
                        if self.attach_count > 1 {
                            self.owe_repair(false);
                        }
                    }
                    self.tell(LinkOutput::Gap(gap));
                }
                Event::ProtocolFault(error) => {
                    self.report("remote_frame", &RemoteError::from(&error))
                }
            }
        }
    }

    fn stop(&mut self, now: Millis) {
        self.stopped = true;
        self.retry_wake = None;
        self.endpoint.detach("the link stopped");
        self.take_events(now);
        let error =
            host_request_unanswered_error("the link stopped", UnansweredReason::LinkStopped);
        for request in std::mem::take(&mut self.pending).into_values() {
            self.settled.push_back((request.after, Err(error.clone())));
        }
        self.set_state(RemoteLinkState::Stopped, None, now);
    }

    /// Drop a live connection, and end the wait before the next dial.
    fn redial(&mut self, now: Millis) {
        if self.endpoint.connected() {
            self.skip_next_backoff = true;
            self.quiet_detach = true;
            self.endpoint.detach("reconnecting");
            self.take_events(now);
            self.quiet_detach = false;
        }
        self.skip_next_backoff |= self.round_over;
        self.retry_wake = None;
    }

    fn post(&mut self, command: PtyCommand, now: Millis) -> Result<(), FrameTooLargeError> {
        let renderer_id = command.count("rendererId");
        match (command.kind(), renderer_id) {
            ("setRendererFocus", Some(renderer_id)) => {
                self.renderer_focus
                    .insert(renderer_id, command.texts("sessionIds"));
                return self.send_focus(now);
            }
            ("forgetRenderer", Some(renderer_id)) => {
                self.renderer_focus.shift_remove(&renderer_id);
                self.renderer_ports.remove(&renderer_id);
                return self.send_focus(now);
            }
            ("setTapped", _) => self.tapped = command.texts("sessionIds"),
            _ => {}
        }
        self.send_command(command, now)
    }

    /// What any window shows, as the one renderer the helper knows.
    fn send_focus(&mut self, now: Millis) -> Result<(), FrameTooLargeError> {
        let shown: IndexSet<&String> = self.renderer_focus.values().flatten().collect();
        let command = json!({
            "type": "setRendererFocus",
            "rendererId": HELPER_RENDERER_ID,
            "sessionIds": shown,
        });
        self.send_command_json(command, now)
    }

    fn send_command(&mut self, command: PtyCommand, now: Millis) -> Result<(), FrameTooLargeError> {
        self.send_command_json(command.into(), now)
    }

    fn send_command_json(&mut self, command: Value, now: Millis) -> Result<(), FrameTooLargeError> {
        let message = json!({ "t": "command", "command": command });
        self.endpoint.send(&message, &[], now)
    }

    fn take_port_message(&mut self, message: PortMessage, now: Millis) {
        if self.stopped {
            return;
        }
        let (body, raw) = split_port_message(message);
        let message = LinkToHelperMessage::Port(body).into_json();
        if let Err(error) = self.endpoint.send(&message, &raw.unwrap_or_default(), now) {
            self.log(format!("a renderer's message was dropped: {error}"));
        }
    }

    fn set_state(&mut self, state: RemoteLinkState, detail: Option<String>, now: Millis) {
        if self.state == state && detail.is_none() {
            return;
        }
        if self.state != state {
            self.note_link_time(state, now);
        }
        self.state = state;
        self.tell(LinkOutput::State { state, detail });
    }

    /// Each waiting request counts how long the link was down, for the reason it gives when its wait ends.
    fn note_link_time(&mut self, next_state: RemoteLinkState, now: Millis) {
        for request in self.pending.values_mut() {
            if next_state == RemoteLinkState::Connected {
                if let Some(since) = request.down_since.take() {
                    request.down_for += now.saturating_sub(since);
                }
            } else {
                request.down_since.get_or_insert(now);
            }
        }
    }

    /// A round of the connect loop begins. False when another loop took over, or the link stopped.
    fn begin_cycle(&mut self, generation: u64, now: Millis) -> bool {
        if self.is_superseded(generation) {
            return false;
        }
        let state = if self.ever_connected {
            RemoteLinkState::Reconnecting
        } else {
            RemoteLinkState::Connecting
        };
        self.set_state(state, None, now);
        self.cycle_attached = false;
        self.round_over = false;
        true
    }

    const fn is_superseded(&self, generation: u64) -> bool {
        self.stopped || generation != self.loop_generation
    }

    fn on_attached(&mut self, peer: &PeerHello, now: Millis) {
        self.cycle_attached = true;
        self.attach_count += 1;
        let acknowledged = self.endpoint.stats().acknowledged_offset;
        for request in self.pending.values_mut() {
            if request.end_offset <= acknowledged {
                request.taken_before_attach = true;
            }
        }
        let started_at = text_of(peer.identity.get("startedAt")).unwrap_or_default();
        let before = self.helper_started_at.replace(started_at);
        if before.is_some() && before != self.helper_started_at {
            self.owe_repair(true);
        }
        self.ever_connected = true;
        self.set_state(RemoteLinkState::Connected, None, now);
        let mut sent = self.send_focus(now);
        if sent.is_ok() && !self.tapped.is_empty() {
            let command = json!({ "type": "setTapped", "sessionIds": self.tapped });
            sent = self.send_command_json(command, now);
        }
        if let Err(error) = sent {
            let error = RemoteError::named(FrameTooLargeError::NAME, error.to_string());
            self.report("remote_handler", &error);
            self.log(format!("a handler threw: {}", error.describe()));
            return;
        }
        let attach = self.attach_count;
        self.request_helper(
            HelperMethod::Snapshot,
            json!({}),
            After::Reconcile { attach },
            now,
        );
    }

    fn on_detached(&mut self, reason: String, now: Millis) {
        self.log(format!("connection ended: {reason}"));
        if !self.stopped {
            let detail = (!self.quiet_detach).then_some(reason);
            if self.state == RemoteLinkState::Connected {
                self.set_state(RemoteLinkState::Reconnecting, detail, now);
            } else {
                let state = self.state;
                self.tell(LinkOutput::State { state, detail });
            }
        }
        if let Some(waiter) = self.cycle_waiter.take() {
            self.round_over = !self.stopped;
            let _ = waiter.send(());
        }
    }

    /// Answers were lost for good. The next snapshot settles the requests that wait for them.
    fn owe_repair(&mut self, helper_restarted: bool) {
        let already = self
            .repair_owed
            .as_ref()
            .is_some_and(|owed| owed.helper_restarted);
        self.repair_owed = Some(RepairOwed {
            attach: self.attach_count,
            helper_restarted: helper_restarted || already,
        });
        for request in self.pending.values_mut() {
            request.saw_gap = true;
        }
    }

    /// Settle the requests the host had taken when the drop came. One that is safe to run twice is asked again.
    /// Any other fails, unless the host says it is still at it.
    fn repair_requests(&mut self, snapshot: &HelperSnapshot, helper_restarted: bool, now: Millis) {
        let taken: Vec<u64> = self
            .pending
            .iter()
            .filter(|(_, request)| request.taken_before_attach)
            .map(|(id, _)| *id)
            .collect();
        for id in taken {
            let Some(request) = self.pending.get(&id) else {
                continue;
            };
            if is_repeat_safe_request(&request.method, &request.params) {
                self.send_request(id, now);
                continue;
            }
            // A program that does not say what it runs leaves the request to its own wait.
            let may_still_run = snapshot
                .running
                .as_ref()
                .is_none_or(|running| running.contains(&id));
            if !helper_restarted && may_still_run {
                continue;
            }
            if let Some(request) = self.pending.remove(&id) {
                let mut error = host_request_unanswered_error(
                    format!(
                        "the host's answer to {} was lost when the link dropped",
                        request.method
                    ),
                    UnansweredReason::ReplyLost,
                );
                error.host_gap = Some(YesNo::Yes);
                error.host_took_request = Some(YesNo::Yes);
                self.settled.push_back((request.after, Err(error)));
            }
        }
    }

    /// Bring what this side holds in line with the host's snapshot.
    fn reconcile(&mut self, attach: u64, answer: Answer, now: Millis) {
        let snapshot = match answer.and_then(read_snapshot) {
            Ok(snapshot) => snapshot,
            Err(error) => {
                self.report_defect("remote_reconcile", &error);
                self.log(format!("snapshot failed: {}", error.message));
                return;
            }
        };
        if let Some(owed) = self.repair_owed.take_if(|owed| attach >= owed.attach) {
            self.repair_requests(&snapshot, owed.helper_restarted, now);
        }
        self.tell(LinkOutput::Snapshot(snapshot.clone()));
        let held: HashMap<&str, &HelperSessionRecord> = snapshot
            .sessions
            .iter()
            .map(|record| (record.session_id.as_str(), record))
            .collect();
        let mut lost = Vec::new();
        let mut exits = Vec::new();
        let mut unbound = Vec::new();
        for (session_id, session) in &mut self.sessions {
            if !session.alive {
                continue;
            }
            let pty_id = session.pty_id;
            match held.get(session_id.as_str()) {
                None => {
                    session.alive = false;
                    lost.push(session_id.clone());
                }
                Some(record) if !record.alive => {
                    session.alive = false;
                    exits.push(json!({
                        "type": "exit",
                        "ptyId": pty_id,
                        "sessionId": session_id,
                        "exitCode": record.exit_code.unwrap_or(-1),
                        "signal": null,
                    }));
                }
                Some(record) if record.wire_pty_id != Some(pty_id) => {
                    unbound.push(json!({ "sessionId": session_id, "ptyId": pty_id }));
                }
                Some(_) => {}
            }
        }
        for exit in exits {
            self.tell(LinkOutput::Event(event(exit)));
        }
        for session in unbound {
            self.request_helper(HelperMethod::Rebind, session, After::Rebind, now);
        }
        if !lost.is_empty() {
            self.tell(LinkOutput::SessionsLost(lost));
        }
        let adoptable: Vec<HelperSessionRecord> = snapshot
            .sessions
            .into_iter()
            .filter(|record| record.alive && !self.sessions.contains_key(&record.session_id))
            .collect();
        if !adoptable.is_empty() {
            self.tell(LinkOutput::Adoptable(adoptable));
        }
    }

    fn request_helper(&mut self, method: HelperMethod, params: Value, after: After, now: Millis) {
        self.request(method.as_str(), params, None, Bytes::new(), after, now);
    }

    fn request(
        &mut self,
        method: &str,
        params: Value,
        timeout: Option<Duration>,
        raw: Bytes,
        after: After,
        now: Millis,
    ) {
        let body_bytes = stringify(&request_json(0, method, &params)).len();
        let refusal = if body_bytes > MAX_FRAME_JSON_BYTES - REQUEST_HEADROOM_BYTES {
            Some(format!(
                "The {method} request is too large to send to the host ({body_bytes} bytes)."
            ))
        } else if raw.len() > MAX_FRAME_RAW_BYTES {
            Some(format!(
                "The {method} request carries too much data to send to the host ({} bytes).",
                raw.len()
            ))
        } else {
            None
        };
        if let Some(refusal) = refusal {
            self.settled
                .push_back((after, Err(RemoteError::new(refusal))));
            return;
        }
        let id = self.next_request_id;
        self.next_request_id += 1;
        let timeout = timeout.unwrap_or(self.request_timeout);
        let (timer, answered) = oneshot::channel();
        self.timers.push(Timer {
            request_id: id,
            after: timeout,
            answered,
        });
        self.pending.insert(
            id,
            PendingRequest {
                method: method.to_owned(),
                params,
                raw,
                timeout,
                end_offset: 0,
                taken_before_attach: false,
                saw_gap: false,
                down_since: (self.state != RemoteLinkState::Connected).then_some(now),
                down_for: 0,
                after,
                _timer: timer,
            },
        );
        self.send_request(id, now);
    }

    fn send_request(&mut self, id: u64, now: Millis) {
        let Some(request) = self.pending.get_mut(&id) else {
            return;
        };
        request.taken_before_attach = false;
        let message = request_json(id, &request.method, &request.params);
        let sent = self.endpoint.send(&message, &request.raw, now);
        request.end_offset = self.endpoint.stats().send_offset;
        // Its size was checked when it was made, so this is for a request no check foresaw.
        if let Err(error) = sent
            && let Some(request) = self.pending.remove(&id)
        {
            let error = RemoteError::named(FrameTooLargeError::NAME, error.to_string());
            self.settled.push_back((request.after, Err(error)));
        }
    }

    /// The request's wait is over.
    fn time_out(&mut self, id: u64, now: Millis) {
        let Some(request) = self.pending.remove(&id) else {
            return;
        };
        let timeout_ms = Millis::try_from(request.timeout.as_millis()).unwrap_or(Millis::MAX);
        let down_now = request
            .down_since
            .map_or(0, |since| now.saturating_sub(since));
        let was_down = self.state != RemoteLinkState::Connected
            || (request.down_for + down_now).saturating_mul(2) >= timeout_ms;
        let method = &request.method;
        let waited_seconds = timeout_ms.saturating_add(500) / 1000;
        let mut error = if was_down {
            host_request_unanswered_error(
                format!(
                    "the link to the host was down while {method} waited {waited_seconds} s for an answer"
                ),
                UnansweredReason::LinkDown,
            )
        } else {
            host_request_unanswered_error(
                format!("the host did not answer {method} within {waited_seconds} s"),
                UnansweredReason::NoAnswer,
            )
        };
        let acknowledged = self.endpoint.stats().acknowledged_offset;
        error.host_gap = Some(request.saw_gap.into());
        error.host_took_request = Some((request.end_offset <= acknowledged).into());
        self.settled.push_back((request.after, Err(error)));
    }

    /// A window asks for a session's scrollback, which the host sends to the window's port. The host gets an id
    /// of this link's own, since two windows count theirs alike.
    fn request_scrollback(
        &mut self,
        mut params: Value,
        timeout: Option<Duration>,
        caller: Answering<Option<Value>>,
        now: Millis,
    ) {
        let helper_request_id = self.next_scrollback_id;
        self.next_scrollback_id += 1;
        let number = |key: &str| params.get(key).and_then(count).unwrap_or_default();
        let route = ScrollbackRoute {
            renderer_id: number("rendererId"),
            request_id: number("requestId"),
        };
        self.scrollback_routes.insert(helper_request_id, route);
        if let Some(params) = params.as_object_mut() {
            params.insert("rendererId".to_owned(), HELPER_RENDERER_ID.into());
            params.insert("requestId".to_owned(), helper_request_id.into());
        }
        let after = After::Scrollback {
            helper_request_id,
            route,
            caller,
        };
        self.request(
            "getScrollbackForRenderer",
            params,
            timeout,
            Bytes::new(),
            after,
            now,
        );
    }

    fn settle(&mut self, after: After, answer: Answer, now: Millis) {
        match after {
            After::Caller(caller) => self.effects.push(Effect::Answer(caller, answer)),
            After::Spawn { session, caller } => {
                let answer = with_a_result(answer, "ok");
                if is_true(&answer, "ok") {
                    self.hold_session(session);
                }
                self.effects.push(Effect::Answer(caller, answer));
            }
            After::Scrollback {
                helper_request_id,
                route,
                caller,
            } => {
                let had_no_result = matches!(answer, Ok(None | Some(Value::Null)));
                let answer = with_a_result(answer, "sentToPort");
                // As in the original, which throws before it forgets the route.
                let never_arrived =
                    !had_no_result && self.scrollback_routes.remove(&helper_request_id).is_some();
                if never_arrived && is_true(&answer, "sentToPort") {
                    let failed = json!({
                        "type": "scrollbackFailed",
                        "requestId": route.request_id,
                        "message": "The host sent the terminal replay, and it did not arrive.",
                    });
                    self.post_to(route.renderer_id, PortMessage(members_of(failed)));
                }
                self.effects.push(Effect::Answer(caller, answer));
            }
            After::Reconcile { attach } => self.reconcile(attach, answer, now),
            After::Rebind => {
                if let Err(error) = answer {
                    self.report_defect("remote_rebind", &error);
                    self.log(format!("rebind failed: {}", error.describe()));
                }
            }
            After::Rejoin { session, caller } => {
                let answer = with_a_result(answer, "ok");
                let rejoined = is_true(&answer, "ok");
                if let Err(error) = &answer {
                    self.report_defect("remote_rebind", error);
                    let short_id = first_units(&session.session_id, 8);
                    self.log(format!("rejoin of {short_id} failed: {}", error.message));
                }
                if rejoined {
                    self.hold_session(session);
                }
                self.effects.push(Effect::Rejoined(caller, rejoined));
            }
        }
    }

    fn hold_session(&mut self, session: RemoteSessionRoute) {
        let held = LinkSession {
            pty_id: session.pty_id,
            alive: true,
        };
        self.sessions.insert(session.session_id, held);
    }

    fn on_helper_message(&mut self, json: Value, raw: &Bytes) {
        match HelperToLinkMessage::parse(json) {
            None => {}
            Some(HelperToLinkMessage::Part(header)) => match self.part_joiner.push(header, raw) {
                Ok(Some(joined)) => self.on_helper_message(joined.json, &joined.raw),
                Ok(None) => {}
                Err(error) => {
                    let error = RemoteError::from(&error);
                    self.report("remote_frame", &error);
                    self.log(format!("a message in parts was dropped: {}", error.message));
                }
            },
            Some(HelperToLinkMessage::Reply { id, outcome }) => {
                if let Some(request) = self.pending.remove(&id) {
                    let answer = match outcome {
                        ReplyOutcome::Failed(error) => {
                            Err(from_helper_reply_error(&request.method, error))
                        }
                        ReplyOutcome::RawResult => Ok(Some(String::from_utf8_lossy(raw).into())),
                        ReplyOutcome::Result(result) => Ok(result),
                    };
                    self.settled.push_back((request.after, answer));
                }
            }
            Some(HelperToLinkMessage::Event(event)) => self.on_helper_event(event),
            Some(HelperToLinkMessage::Port(body)) => {
                self.on_helper_port(join_port_message(body, raw))
            }
        }
    }

    fn on_helper_event(&mut self, event: PtyEvent) {
        if event.kind() == "exit"
            && let Some(session) = event
                .text("sessionId")
                .and_then(|session_id| self.sessions.get_mut(session_id))
            && Some(session.pty_id) == event.count("ptyId")
            // The snapshot already told an exit the stream then brought after all.
            && !std::mem::replace(&mut session.alive, false)
        {
            return;
        }
        self.tell(LinkOutput::Event(event));
    }

    fn on_helper_port(&mut self, message: PortMessage) {
        if message.kind() == "data" {
            let session_id = message.text("sessionId").unwrap_or_default();
            let shown_by: Vec<u64> = self
                .renderer_focus
                .iter()
                .filter(|(_, shown)| shown.iter().any(|shown| shown == session_id))
                .map(|(renderer_id, _)| *renderer_id)
                .collect();
            for renderer_id in shown_by {
                self.post_to(renderer_id, message.clone());
            }
            return;
        }
        let route = message
            .count("requestId")
            .and_then(|request_id| self.scrollback_routes.remove(&request_id));
        if let Some(route) = route {
            self.post_to(
                route.renderer_id,
                message.with("requestId", route.request_id),
            );
        }
    }
}

fn members_of(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(members) => members,
        _ => Map::new(),
    }
}

/// The original reads `key` of what a request gave. When it gave nothing, that throws.
fn with_a_result(answer: Answer, key: &str) -> Answer {
    let nothing = match &answer {
        Ok(None) => "undefined",
        Ok(Some(Value::Null)) => "null",
        _ => return answer,
    };
    Err(RemoteError::named(
        "TypeError",
        format!("Cannot read properties of {nothing} (reading '{key}')"),
    ))
}

fn is_true(answer: &Answer, key: &str) -> bool {
    let result = answer.as_ref().ok().and_then(Option::as_ref);
    result.and_then(|result| result.get(key)) == Some(&Value::Bool(true))
}

fn read_snapshot(answer: Option<Value>) -> Result<HelperSnapshot, RemoteError> {
    serde_json::from_value(answer.unwrap_or_default()).map_err(|error| {
        RemoteError::named(
            "TypeError",
            format!("the host's snapshot cannot be read: {error}"),
        )
    })
}

struct Shared {
    core: Mutex<Core>,
    connect: Connect,
    reconnect: Reconnect,
    tick_interval: Duration,
    clock: Clock,
    listener: LinkListener,
    outbox: Outbox<Effect>,
    runtime: Handle,
}

/// One host's link. A clone is the same link.
#[derive(Clone)]
pub struct RemoteLink(Arc<Shared>);

impl RemoteLink {
    /// A link that does nothing until [`Self::start`]. It needs a Tokio runtime, and runs in the one it is made in.
    ///
    /// The listener hears everything in order, one at a time and with no lock held, so it may call back in.
    #[must_use]
    pub fn new(options: RemoteLinkOptions, listener: LinkListener) -> Self {
        Self(Arc::new(Shared {
            core: Mutex::new(Core::new(&options)),
            tick_interval: options.endpoint.tick_interval(),
            connect: options.connect,
            reconnect: options.reconnect,
            clock: options.clock,
            listener,
            outbox: Outbox::default(),
            runtime: Handle::current(),
        }))
    }

    #[must_use]
    pub fn state(&self) -> RemoteLinkState {
        lock(&self.0.core).state
    }

    /// Dial the host, and dial again whenever the connection drops.
    pub fn start(&self) {
        let generation = self.0.with(|core, _| {
            if !std::mem::replace(&mut core.stopped, false) {
                return None;
            }
            core.loop_generation += 1;
            Some(core.loop_generation)
        });
        if let Some(generation) = generation {
            let shared = Arc::clone(&self.0);
            // The first round begins here, as the original's loop does before its first `await`.
            if shared.with(|core, now| core.begin_cycle(generation, now)) {
                self.0.runtime.spawn(shared.connect_loop(generation));
            }
        }
    }

    /// Let go of the host. Its agents keep running there.
    pub fn stop(&self) {
        self.0.with(Core::stop);
    }

    /// The app quits: the same as [`Self::stop`]. Nothing is sent, so no agent is ended.
    pub fn shutdown(&self) {
        self.stop();
    }

    /// Dial again at once. A live connection is dropped first, because a dead one can look alive for a while.
    pub fn redial_now(&self) {
        let stopped = self.0.with(|core, now| {
            if !core.stopped {
                core.redial(now);
            }
            core.stopped
        });
        if stopped {
            self.start();
        }
    }

    /// PTYs the app already holds on this host. The next snapshot binds them.
    pub fn adopt_sessions(&self, routes: impl IntoIterator<Item = RemoteSessionRoute>) {
        self.0.with(|core, _| {
            routes
                .into_iter()
                .for_each(|route| core.hold_session(route))
        });
    }

    /// Take back sessions the host kept running while the app was closed. The answers keep the routes' order.
    ///
    /// # Errors
    /// When the host did not say what it holds. No session was taken then.
    pub fn rejoin_sessions(&self, routes: Vec<RemoteSessionRoute>) -> Awaited<Vec<Rejoined>> {
        let snapshot = self.request_helper(HelperMethod::Snapshot, json!({}), None);
        let link = self.clone();
        run_to_end(&self.0.runtime, async move {
            let snapshot = read_snapshot(snapshot.await?)?;
            let is_alive = |route: &RemoteSessionRoute| {
                snapshot
                    .sessions
                    .iter()
                    .rfind(|record| record.session_id == route.session_id)
                    .is_some_and(|record| record.alive)
            };
            let answers: Vec<_> = routes
                .into_iter()
                .map(|route| {
                    let session_id = route.session_id.clone();
                    (session_id, is_alive(&route).then(|| link.rejoin(route)))
                })
                .collect();
            let mut rejoined = Vec::with_capacity(answers.len());
            for (session_id, answer) in answers {
                rejoined.push(Rejoined {
                    session_id,
                    rejoined: match answer {
                        Some(answer) => answer.await.unwrap_or(false),
                        None => false,
                    },
                });
            }
            Ok(rejoined)
        })
    }

    fn rejoin(&self, session: RemoteSessionRoute) -> oneshot::Receiver<bool> {
        let (caller, answer) = oneshot::channel();
        let params = json!({ "sessionId": session.session_id, "ptyId": session.pty_id });
        self.0.with(|core, now| {
            let after = After::Rejoin { session, caller };
            core.request_helper(HelperMethod::Rebind, params, after, now);
        });
        answer
    }

    /// Send a command, now or when the link is back.
    ///
    /// # Errors
    /// When the command does not fit a frame. Nothing was sent then.
    pub fn post(&self, command: PtyCommand) -> Result<(), FrameTooLargeError> {
        self.0.with(|core, now| core.post(command, now))
    }

    /// Show this host's terminals in a window.
    pub fn attach_renderer_port(&self, renderer_id: u64, port: Arc<dyn RendererPort>) {
        self.hold_renderer_port(renderer_id, Arc::clone(&port));
        self.listen_to_renderer_port(renderer_id, &port);
    }

    /// The first half of an attach: output goes to the port from now on.
    pub(super) fn hold_renderer_port(&self, renderer_id: u64, port: Arc<dyn RendererPort>) {
        self.0
            .with(|core, _| core.renderer_ports.insert(renderer_id, port));
    }

    /// The other half. It calls the port, so no lock may be held.
    pub(super) fn listen_to_renderer_port(&self, renderer_id: u64, port: &Arc<dyn RendererPort>) {
        let link = Arc::downgrade(&self.0);
        port.listen(Box::new(move |input| {
            let Some(link) = link.upgrade() else { return };
            link.with(|core, now| match input {
                PortInput::Message(message) => core.take_port_message(message, now),
                PortInput::Closed => {
                    core.renderer_ports.remove(&renderer_id);
                    core.renderer_focus.shift_remove(&renderer_id);
                }
            });
        }));
    }

    /// Ask the host's pty host. The request goes out in this call. Awaiting it only waits for the answer.
    pub fn request(
        &self,
        method: &str,
        params: Value,
        timeout: Option<Duration>,
    ) -> Awaited<Option<Value>> {
        self.ask(|core, caller, now| {
            let after = match method {
                "getScrollbackForRenderer" => {
                    return core.request_scrollback(params, timeout, caller, now);
                }
                "spawn" => match route_of(&params) {
                    Some(session) => After::Spawn { session, caller },
                    None => After::Caller(caller),
                },
                _ => After::Caller(caller),
            };
            core.request(method, params, timeout, Bytes::new(), after, now);
        })
    }

    /// Ask what only the helper answers.
    pub fn request_helper(
        &self,
        method: HelperMethod,
        params: Value,
        timeout: Option<Duration>,
    ) -> Awaited<Option<Value>> {
        self.request_helper_raw(method, params, Bytes::new(), timeout)
    }

    /// The same, with bytes that are no JSON.
    pub fn request_helper_raw(
        &self,
        method: HelperMethod,
        params: Value,
        raw: Bytes,
        timeout: Option<Duration>,
    ) -> Awaited<Option<Value>> {
        self.ask(move |core, caller, now| {
            core.request(
                method.as_str(),
                params,
                timeout,
                raw,
                After::Caller(caller),
                now,
            );
        })
    }

    fn ask(
        &self,
        send: impl FnOnce(&mut Core, Answering<Option<Value>>, Millis),
    ) -> Awaited<Option<Value>> {
        let (caller, answer) = Awaited::new();
        self.0.with(|core, now| send(core, caller, now));
        answer
    }
}

/// The session and PTY a spawn names.
fn route_of(params: &Value) -> Option<RemoteSessionRoute> {
    Some(RemoteSessionRoute {
        session_id: params.get("sessionId")?.as_str()?.to_owned(),
        pty_id: count(params.get("ptyId")?)?,
    })
}

impl Shared {
    /// Change the state, then hand out what came of it.
    fn with<T>(self: &Arc<Self>, change: impl FnOnce(&mut Core, Millis) -> T) -> T {
        let now = (self.clock)();
        let (given, timers) = {
            let mut core = lock(&self.core);
            let given = change(&mut core, now);
            core.finish(now);
            self.outbox.add(core.effects.drain(..));
            (given, std::mem::take(&mut core.timers))
        };
        for timer in timers {
            self.start_timer(timer);
        }
        self.outbox.hand_out(|effect| match effect {
            Effect::Tell(output) => (self.listener)(output),
            Effect::Post(port, message) => port.post_message(message),
            // A caller that stopped waiting needs no answer.
            Effect::Answer(caller, answer) => drop(caller.send(answer)),
            Effect::Rejoined(caller, rejoined) => drop(caller.send(rejoined)),
        });
        given
    }

    fn start_timer(self: &Arc<Self>, timer: Timer) {
        let link: Weak<Self> = Arc::downgrade(self);
        let delay = timer_delay(timer.after.as_secs_f64() * 1000.0);
        self.runtime.spawn(async move {
            tokio::select! {
                () = tokio::time::sleep(delay) => {
                    if let Some(link) = link.upgrade() {
                        link.with(|core, now| core.time_out(timer.request_id, now));
                    }
                }
                _ = timer.answered => {}
            }
        });
    }

    /// Dial, wait for the connection to end, wait a while, and again. The first round has begun.
    async fn connect_loop(self: Arc<Self>, generation: u64) {
        let mut failures = 0;
        loop {
            match (self.connect)().await {
                Ok(connection) => match self.take_connection(generation, connection) {
                    Some(ended) => {
                        // An error means the link dropped the waiter, which is an end too.
                        let _ = ended.await;
                    }
                    None => return,
                },
                Err(error) => self.with(|core, now| {
                    if !core.is_superseded(generation) {
                        core.round_over = true;
                        core.log(format!("could not connect: {}", error.message));
                        core.set_state(RemoteLinkState::Reconnecting, Some(error.message), now);
                    }
                }),
            }
            let wake = self.with(|core, _| {
                failures = if core.cycle_attached { 0 } else { failures + 1 };
                if core.is_superseded(generation) {
                    return None;
                }
                let (wake, woken) = oneshot::channel();
                core.retry_wake = Some(wake);
                core.round_over = false;
                Some((std::mem::take(&mut core.skip_next_backoff), woken))
            });
            let Some((skip_backoff, woken)) = wake else {
                return;
            };
            tokio::select! {
                () = tokio::time::sleep(self.retry_delay(failures, skip_backoff)) => {}
                _ = woken => {}
            }
            if !self.with(|core, now| core.begin_cycle(generation, now)) {
                return;
            }
        }
    }

    fn retry_delay(&self, failures: u32, skip_backoff: bool) -> Duration {
        if skip_backoff {
            return timer_delay(0.0);
        }
        let delay = self
            .reconnect
            .initial_delay
            .saturating_mul(1 << failures.min(10));
        timer_delay(delay.min(self.reconnect.max_delay).as_secs_f64() * 1000.0)
    }

    /// Talk over a new connection. Gives what ends with it, or `None` when this loop is no longer the link's.
    fn take_connection(
        self: &Arc<Self>,
        generation: u64,
        mut connection: Connection,
    ) -> Option<oneshot::Receiver<()>> {
        let (id, ended) = self.with(|core, now| {
            if core.is_superseded(generation) {
                connection.output.destroy();
                return None;
            }
            let (waiter, ended) = oneshot::channel();
            core.cycle_waiter = Some(waiter);
            Some((core.endpoint.attach(connection.output, now), ended))
        })?;
        drive(
            &self.runtime,
            Arc::clone(self),
            id,
            connection.input,
            self.tick_interval,
        );
        Some(ended)
    }
}

impl ConnectionOwner for Shared {
    fn stream_event(self: &Arc<Self>, id: ConnectionId, event: StreamEvent) -> bool {
        self.with(|core, _| feed(&mut core.endpoint, id, event));
        lock(&self.core).endpoint.holds(id)
    }

    fn tick(self: &Arc<Self>, id: ConnectionId) -> bool {
        self.with(|core, now| core.endpoint.tick(id, now));
        lock(&self.core).endpoint.holds(id)
    }
}

#[cfg(test)]
mod unreadable_answers {
    use super::*;

    #[test]
    fn a_snapshot_that_is_none_is_an_error_and_not_an_empty_host() {
        for answer in [None, Some(json!(5))] {
            let error = read_snapshot(answer).map(drop).expect_err("no snapshot");
            assert_eq!(error.name, "TypeError");
            let words = "the host's snapshot cannot be read: ";
            assert!(error.message.starts_with(words), "{}", error.message);
        }
    }
}
