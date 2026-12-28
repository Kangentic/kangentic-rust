//! One side of the link between this computer and a host. The helper and the link both use it.
//!
//! It outlives any one connection. A connection is a stream handed to [`ResumeEndpoint::attach`], and when it
//! dies the endpoint keeps what it sent, waits for the next one, and the two sides go on where each stopped.
//!
//! - Everything sent with [`ResumeEndpoint::send`] is a sequenced frame, kept until the peer acknowledges it. A
//!   new connection starts with a hello whose offset is the next byte the sender expects, so the peer replays
//!   exactly what was lost.
//! - A peer that cannot replay, because it dropped old frames at its limit or it restarted, sends a `reset`
//!   that says where its stream goes on. The layer above answers a [`Event::Gap`] with a snapshot.
//! - Damage ends the connection and never reaches the owner as a message. So do a silent peer, a queue that
//!   stopped draining, and a peer that is refused. The owner then connects again.
//!
//! The endpoint does no input or output and has no clock. The owner feeds it what happened, then takes events
//! with [`ResumeEndpoint::next_event`] until there is none. One frame is taken at a time, so an answer the
//! owner sends goes out before the next message is read.

use std::collections::VecDeque;
use std::time::Duration;

use bytes::Bytes;
use kangentic_shared_types::Number;
use serde_json::{Map, Value, json};

use super::frame_codec::{
    DecodedFrame, FrameDecoder, FrameError, FrameTooLargeError, encode_control_frame, encode_frame,
    frame_kind,
};
use crate::Millis;
use crate::json::text_of;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Link,
    Helper,
}

impl Role {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Link => "link",
            Self::Helper => "helper",
        }
    }
}

/// The oldest protocol version a side accepts and the newest it speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProtocolRange {
    pub min: i64,
    pub max: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PeerHello {
    pub protocol: ProtocolRange,
    pub role: Role,
    /// Whatever the peer's owner wants this side to know, such as an install id.
    pub identity: Map<String, Value>,
}

impl PeerHello {
    fn parse(json: &Value) -> Option<Self> {
        let hello = json.as_object()?;
        let whole = |key: &str| Number::new(hello.get("protocol")?.get(key)?.as_f64()?).as_i64();
        let protocol = ProtocolRange {
            min: whole("min")?,
            max: whole("max")?,
        };
        let role = match hello.get("role")?.as_str()? {
            "link" => Role::Link,
            "helper" => Role::Helper,
            _ => return None,
        };
        let identity = hello
            .get("identity")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        Some(Self {
            protocol,
            role,
            identity,
        })
    }

    fn to_json(&self) -> Value {
        json!({
            "protocol": { "min": self.protocol.min, "max": self.protocol.max },
            "role": self.role.as_str(),
            "identity": self.identity,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GapDirection {
    /// Bytes this side never received.
    Incoming,
    /// Bytes the peer asked for and this side could not replay.
    Outgoing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GapCause {
    Retention,
    PeerAhead,
}

impl GapCause {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Retention => "retention",
            Self::PeerAhead => "peer-ahead",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GapInfo {
    pub direction: GapDirection,
    pub lost_from: u64,
    pub lost_to: u64,
    pub cause: GapCause,
}

/// What the endpoint tells its owner.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Message {
        /// `None` when the frame had no JSON body.
        json: Option<Value>,
        raw: Bytes,
    },
    /// Only for an owner that vets its peers. Nothing goes on until [`ResumeEndpoint::answer_vet`].
    Vet(PeerHello),
    Attached {
        protocol_version: i64,
        peer: PeerHello,
    },
    /// A connection ended. `was_active` is false for one that never got past its handshake.
    Detached {
        reason: String,
        was_active: bool,
    },
    Gap(GapInfo),
    /// The peer sent a frame that passed its checksums and still breaks the protocol, so it is the peer's encoder
    /// and not the wire. The connection ends either way.
    ProtocolFault(FrameError),
}

/// The byte stream of one connection.
pub trait LinkStream: Send {
    /// Queue the bytes. It never waits.
    fn write(&mut self, bytes: Bytes);
    /// Every byte queued that the system has not taken yet: `writableLength`.
    fn queued_bytes(&self) -> usize;
    /// Send what is queued and close, then cut the connection after this long whatever is left.
    fn end(&mut self, destroy_after: Duration);
    /// Cut the connection now.
    fn destroy(&mut self);
}

/// A connection an endpoint was given, so what happens on it can be told apart from an older one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ConnectionId(u64);

#[derive(Debug, Clone)]
pub struct EndpointOptions {
    pub role: Role,
    pub protocol: ProtocolRange,
    pub identity: Map<String, Value>,
    /// The owner answers an [`Event::Vet`] for each peer.
    pub vets_peers: bool,
    pub limits: EndpointLimits,
}

#[derive(Debug, Clone, Copy)]
pub struct EndpointLimits {
    /// Sent bytes kept for a replay. Past this the oldest go, and a resume past them is a gap.
    ///
    /// Above the queue a connection may hold, with 8 MiB for what is already on its way: a connection dropped for
    /// a queue that stopped draining then resumes with every frame.
    pub retain_limit_bytes: usize,
    /// Acknowledge after this many received bytes.
    pub ack_every_bytes: u64,
    /// Acknowledge at least this often while any is owed.
    pub ack_interval_ms: Millis,
    /// Send a heartbeat after this long with nothing sent.
    pub heartbeat_ms: Millis,
    /// A connection with no frame from the peer for this long is dead.
    pub dead_after_ms: Millis,
    /// A connection whose unsent queue passes this is stuck behind a dead network.
    pub max_writable_bytes: usize,
}

impl Default for EndpointLimits {
    fn default() -> Self {
        Self {
            retain_limit_bytes: 24 * 1024 * 1024,
            ack_every_bytes: 64 * 1024,
            ack_interval_ms: 500,
            heartbeat_ms: 5_000,
            dead_after_ms: 20_000,
            max_writable_bytes: 16 * 1024 * 1024,
        }
    }
}

impl EndpointLimits {
    /// How often [`ResumeEndpoint::tick`] is due for each connection, counted from its attach.
    #[must_use]
    pub fn tick_interval(&self) -> Duration {
        Duration::from_millis(self.ack_interval_ms.min(self.heartbeat_ms))
    }
}

/// How long a refused connection gets to carry the reason before it is cut.
const REFUSAL_LINGER: Duration = Duration::from_millis(1_000);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EndpointStats {
    pub send_offset: u64,
    /// How far into this side's stream the peer has said it received.
    pub acknowledged_offset: u64,
    pub receive_offset: u64,
    pub retained_bytes: usize,
    pub retained_frames: usize,
}

struct RetainedFrame {
    offset: u64,
    frame: Bytes,
}

impl RetainedFrame {
    fn end(&self) -> u64 {
        self.offset + self.frame.len() as u64
    }
}

struct Connection {
    id: ConnectionId,
    stream: Box<dyn LinkStream>,
    decoder: FrameDecoder,
    ready: bool,
    last_received_at: Millis,
    last_sent_at: Millis,
    received_since_ack: u64,
    /// Every byte queued onto it so far.
    written_bytes: usize,
    /// Where the replay it opened with ends, counted in `written_bytes`.
    replay_end: usize,
}

impl Connection {
    /// How much of the replay it opened with has not left its queue. The queue's limit leaves that out: a limit
    /// below what is replayed would end the very connection it is replayed onto, on every reconnect.
    fn replay_still_queued(&self) -> usize {
        let left = self
            .written_bytes
            .saturating_sub(self.stream.queued_bytes());
        self.replay_end.saturating_sub(left)
    }
}

/// A hello that waits for the owner's answer.
struct Vetting {
    connection: ConnectionId,
    peer: PeerHello,
    version: i64,
    resume_from: u64,
}

pub struct ResumeEndpoint {
    options: EndpointOptions,
    /// The connection frames flow over: its handshake passed and it replaced any earlier one.
    active: Option<Connection>,
    /// A connection still shaking hands. It replaces the active one only once its peer is accepted, so a stranger
    /// that is refused never knocks the owner off.
    pending: Option<Connection>,
    next_connection: u64,
    send_offset: u64,
    receive_offset: u64,
    acknowledged_offset: u64,
    retained: VecDeque<RetainedFrame>,
    retained_byte_count: usize,
    /// A peer has taken up this process's stream. Until one has, an offset a peer names counts bytes of a stream
    /// before this process, and cannot be compared with this side's own.
    peer_follows_this_stream: bool,
    /// The offset a hello named that was answered with a reset, until the peer shows it read the reset. A
    /// connection can die with the reset unread, and the peer then names the same offset again.
    offset_awaiting_reset: Option<u64>,
    vetting: Option<Vetting>,
    /// The owner has a message from this connection, and an acknowledgement may be due after what it sends back.
    message_taken_on: Option<ConnectionId>,
    frames: VecDeque<(ConnectionId, DecodedFrame)>,
    events: VecDeque<Event>,
}

impl ResumeEndpoint {
    #[must_use]
    pub fn new(options: EndpointOptions) -> Self {
        Self {
            options,
            active: None,
            pending: None,
            next_connection: 0,
            send_offset: 0,
            receive_offset: 0,
            acknowledged_offset: 0,
            retained: VecDeque::new(),
            retained_byte_count: 0,
            peer_follows_this_stream: false,
            offset_awaiting_reset: None,
            vetting: None,
            message_taken_on: None,
            frames: VecDeque::new(),
            events: VecDeque::new(),
        }
    }

    #[must_use]
    pub const fn connected(&self) -> bool {
        self.active.is_some()
    }

    /// Whether this connection is still in use.
    #[must_use]
    pub fn holds(&self, id: ConnectionId) -> bool {
        self.is_live(id)
    }

    #[must_use]
    pub const fn limits(&self) -> &EndpointLimits {
        &self.options.limits
    }

    #[must_use]
    pub fn stats(&self) -> EndpointStats {
        EndpointStats {
            send_offset: self.send_offset,
            acknowledged_offset: self.acknowledged_offset,
            receive_offset: self.receive_offset,
            retained_bytes: self.retained_byte_count,
            retained_frames: self.retained.len(),
        }
    }

    /// Send a message in order. It is kept until acknowledged, and written at once when a connection is up.
    ///
    /// # Errors
    /// When the message does not fit a frame. Nothing was sent or kept.
    pub fn send(
        &mut self,
        message: &Value,
        raw: &[u8],
        now: Millis,
    ) -> Result<(), FrameTooLargeError> {
        let frame = encode_frame(frame_kind::MESSAGE, self.send_offset, Some(message), raw)?;
        self.retained.push_back(RetainedFrame {
            offset: self.send_offset,
            frame: frame.clone(),
        });
        self.retained_byte_count += frame.len();
        self.send_offset += frame.len() as u64;
        while self.retained_byte_count > self.options.limits.retain_limit_bytes
            && self.retained.len() > 1
        {
            self.drop_oldest_retained();
        }
        if let Some(active) = &self.active {
            let id = active.id;
            self.write(id, frame, now);
        }
        Ok(())
    }

    /// Start talking over a new connection. It replaces the active one when its handshake passes, not before,
    /// and replaces one still shaking hands at once.
    ///
    /// The owner then calls [`Self::tick`] for it every [`EndpointLimits::tick_interval`].
    pub fn attach(&mut self, stream: Box<dyn LinkStream>, now: Millis) -> ConnectionId {
        if let Some(pending) = &self.pending {
            let id = pending.id;
            self.drop_connection(id, "replaced by a newer connection attempt".to_owned());
        }
        let id = ConnectionId(self.next_connection);
        self.next_connection += 1;
        self.pending = Some(Connection {
            id,
            stream,
            decoder: FrameDecoder::new(self.receive_offset),
            ready: false,
            last_received_at: now,
            last_sent_at: now,
            received_since_ack: 0,
            written_bytes: 0,
            replay_end: 0,
        });
        let hello = PeerHello {
            protocol: self.options.protocol,
            role: self.options.role,
            identity: self.options.identity.clone(),
        };
        let hello = encode_control_frame(
            frame_kind::HELLO,
            self.receive_offset,
            Some(&hello.to_json()),
        );
        self.write(id, hello, now);
        id
    }

    /// Start a new stream at offset 0, for a peer that is another process than the one these offsets belonged to.
    ///
    /// The hello already written on this connection still names the old receive offset. The peer answers that
    /// with a reset, and the next connection's hello names 0.
    pub fn begin_new_stream(&mut self) {
        self.retained.clear();
        self.retained_byte_count = 0;
        self.send_offset = 0;
        self.receive_offset = 0;
        self.acknowledged_offset = 0;
        self.peer_follows_this_stream = false;
        self.offset_awaiting_reset = None;
        for connection in [&mut self.pending, &mut self.active].into_iter().flatten() {
            connection.decoder.set_expected_offset(0);
        }
    }

    /// End every connection. What was sent stays kept for the next one.
    pub fn detach(&mut self, reason: &str) {
        let connections =
            [&self.pending, &self.active].map(|slot| slot.as_ref().map(|connection| connection.id));
        for id in connections.into_iter().flatten() {
            self.drop_connection(id, reason.to_owned());
        }
    }

    /// Bytes arrived on a connection.
    pub fn receive(&mut self, id: ConnectionId, chunk: &[u8]) {
        let Some(connection) = self.connection(id) else {
            return;
        };
        match connection.decoder.push(chunk) {
            Ok(frames) => self
                .frames
                .extend(frames.into_iter().map(|frame| (id, frame))),
            Err(error) => {
                let reason = format!("the stream is damaged ({}: {error})", error.code.as_str());
                if error.code.is_protocol_fault() {
                    self.events.push_back(Event::ProtocolFault(error));
                }
                self.drop_connection(id, reason);
            }
        }
    }

    /// The peer will send no more on this connection.
    pub fn stream_ended(&mut self, id: ConnectionId) {
        self.drop_connection(id, "the peer ended the connection".to_owned());
    }

    pub fn stream_closed(&mut self, id: ConnectionId) {
        self.drop_connection(id, "the connection closed".to_owned());
    }

    pub fn stream_failed(&mut self, id: ConnectionId, message: &str) {
        self.drop_connection(id, format!("the connection failed: {message}"));
    }

    /// The connection's interval passed.
    pub fn tick(&mut self, id: ConnectionId, now: Millis) {
        let limits = self.options.limits;
        let Some(connection) = self.connection(id) else {
            return;
        };
        let silent_for = now.saturating_sub(connection.last_received_at);
        if silent_for > limits.dead_after_ms {
            let seconds = (silent_for + 500) / 1000;
            self.drop_connection(id, format!("no frame from the peer for {seconds} s"));
            return;
        }
        if !connection.ready {
            return;
        }
        if connection.received_since_ack > 0 {
            self.send_ack(id, now);
        }
        let Some(connection) = self.connection(id) else {
            return;
        };
        if now.saturating_sub(connection.last_sent_at) >= limits.heartbeat_ms {
            self.write(
                id,
                encode_control_frame(frame_kind::HEARTBEAT, 0, None),
                now,
            );
        }
    }

    /// The next thing the owner has to know. Call it after each input until it gives `None`.
    pub fn next_event(&mut self, now: Millis) -> Option<Event> {
        loop {
            if let Some(event) = self.events.pop_front() {
                return Some(event);
            }
            if let Some(id) = self.message_taken_on.take() {
                self.acknowledge_when_due(id, now);
                continue;
            }
            if self.vetting.is_some() {
                return None;
            }
            let (id, frame) = self.frames.pop_front()?;
            let Some(connection) = self.connection(id) else {
                continue;
            };
            connection.last_received_at = now;
            self.handle_frame(id, frame, now);
        }
    }

    /// The owner's answer to [`Event::Vet`]: the reason to refuse the peer, in words it is told, or `None`.
    ///
    /// An owner that has to call [`Self::begin_new_stream`] for this peer does so before it answers.
    pub fn answer_vet(&mut self, refusal: Option<String>, now: Millis) {
        let Some(vetting) = self.vetting.take() else {
            return;
        };
        match refusal {
            Some(reason) => self.refuse(vetting.connection, reason),
            None => self.accept(vetting, now),
        }
    }

    fn connection(&mut self, id: ConnectionId) -> Option<&mut Connection> {
        [&mut self.active, &mut self.pending]
            .into_iter()
            .flatten()
            .find(|connection| connection.id == id)
    }

    fn is_live(&self, id: ConnectionId) -> bool {
        [&self.active, &self.pending]
            .into_iter()
            .flatten()
            .any(|connection| connection.id == id)
    }

    fn write(&mut self, id: ConnectionId, frame: Bytes, now: Millis) {
        let max_writable_bytes = self.options.limits.max_writable_bytes;
        let Some(connection) = self.connection(id) else {
            return;
        };
        connection.last_sent_at = now;
        connection.written_bytes += frame.len();
        connection.stream.write(frame);
        let queued = connection.stream.queued_bytes();
        if queued.saturating_sub(connection.replay_still_queued()) > max_writable_bytes {
            self.drop_connection(id, "the send queue stopped draining".to_owned());
        }
    }

    fn handle_frame(&mut self, id: ConnectionId, frame: DecodedFrame, now: Millis) {
        let Some(connection) = self.connection(id) else {
            return;
        };
        if !connection.ready {
            if frame.kind == frame_kind::HELLO {
                self.complete_handshake(id, &frame, now);
            } else {
                self.drop_connection(id, "the peer did not start with a hello".to_owned());
            }
            return;
        }
        match frame.kind {
            frame_kind::MESSAGE => self.take_message(id, frame),
            frame_kind::ACK => self.acknowledge(id, frame.offset),
            frame_kind::RESET => {
                let lost_from = std::mem::replace(&mut self.receive_offset, frame.offset);
                let cause = frame.json.as_ref().and_then(|json| json.get("cause"));
                let cause = if cause.and_then(Value::as_str) == Some("peer-ahead") {
                    GapCause::PeerAhead
                } else {
                    GapCause::Retention
                };
                self.events.push_back(Event::Gap(GapInfo {
                    direction: GapDirection::Incoming,
                    lost_from,
                    lost_to: frame.offset,
                    cause,
                }));
            }
            frame_kind::CLOSE => {
                let reason = frame.json.as_ref().and_then(|json| json.get("reason"));
                let reason = text_of(reason).unwrap_or_else(|| "no reason given".to_owned());
                self.drop_connection(id, format!("the peer hung up: {reason}"));
            }
            // A heartbeat, a second hello, or a kind from a newer peer: nothing to do.
            _ => {}
        }
    }

    fn take_message(&mut self, id: ConnectionId, frame: DecodedFrame) {
        // The peer replays from the offset this side's hello named, and the old connection can deliver those same
        // frames until the new handshake drops it. A frame already taken is not taken twice.
        let end = frame.offset.saturating_add(frame.byte_length);
        if end <= self.receive_offset {
            return;
        }
        self.receive_offset = end;
        if let Some(connection) = self.connection(id) {
            connection.received_since_ack += frame.byte_length;
        }
        self.events.push_back(Event::Message {
            json: frame.json,
            raw: frame.raw,
        });
        self.message_taken_on = Some(id);
    }

    fn acknowledge_when_due(&mut self, id: ConnectionId, now: Millis) {
        let ack_every_bytes = self.options.limits.ack_every_bytes;
        if self
            .connection(id)
            .is_some_and(|connection| connection.received_since_ack >= ack_every_bytes)
        {
            self.send_ack(id, now);
        }
    }

    fn complete_handshake(&mut self, id: ConnectionId, frame: &DecodedFrame, now: Millis) {
        let Some(peer) = frame.json.as_ref().and_then(PeerHello::parse) else {
            self.refuse(id, "the peer sent a malformed hello".to_owned());
            return;
        };
        let own = self.options.protocol;
        let version = own.max.min(peer.protocol.max);
        if version < own.min.max(peer.protocol.min) {
            self.refuse(
                id,
                format!(
                    "no protocol version in common (this side {} to {}, the peer {} to {})",
                    own.min, own.max, peer.protocol.min, peer.protocol.max
                ),
            );
            return;
        }
        let vetting = Vetting {
            connection: id,
            peer,
            version,
            resume_from: frame.offset,
        };
        if self.options.vets_peers {
            self.events.push_back(Event::Vet(vetting.peer.clone()));
            self.vetting = Some(vetting);
        } else {
            self.accept(vetting, now);
        }
    }

    /// The peer takes over from the connection that was active, whatever that one's state. Under a dropped
    /// network the old connection stays open with no one reading it.
    fn accept(&mut self, vetting: Vetting, now: Millis) {
        let Vetting {
            connection: id,
            peer,
            version,
            resume_from,
        } = vetting;
        // Out of its slot first, so the drop below cannot be this one's.
        let Some(mut connection) = self.pending.take_if(|pending| pending.id == id) else {
            return;
        };
        if let Some(active) = &self.active {
            let replaced = active.id;
            self.drop_connection(replaced, "replaced by a newer connection".to_owned());
        }
        connection.ready = true;
        self.active = Some(connection);
        // An offset of a stream from before this process, which `replay` answers with a reset, says nothing of
        // this one.
        if self.peer_follows_this_stream && Some(resume_from) != self.offset_awaiting_reset {
            self.note_acknowledged(resume_from);
        }
        if !self.replay(id, resume_from, now) {
            return;
        }
        self.peer_follows_this_stream = true;
        self.events.push_back(Event::Attached {
            protocol_version: version,
            peer,
        });
    }

    /// Send the peer what it has not got, from the offset its hello named. False when the connection was dropped.
    fn replay(&mut self, id: ConnectionId, resume_from: u64, now: Millis) -> bool {
        // A peer at 0 is not told to start a new stream here. Offsets cannot say which side restarted, and the app
        // holds unanswered requests a restarted helper must still get. Only the helper knows a new boot, and it
        // starts a new stream before this runs.
        let from_an_older_stream = resume_from > 0
            && (!self.peer_follows_this_stream || Some(resume_from) == self.offset_awaiting_reset);
        let on_a_frame_boundary = resume_from == self.send_offset
            || self
                .retained
                .iter()
                .any(|entry| entry.offset == resume_from);
        // An offset inside a frame is left over from an older stream, or from a reset that was lost. A refusal and
        // a redial would name the same offset again forever. A reset tells the peer where this stream is.
        if resume_from > self.send_offset
            || from_an_older_stream
            || (resume_from > self.retained_start_offset() && !on_a_frame_boundary)
        {
            return self.replay_from_held(id, resume_from, now);
        }
        self.offset_awaiting_reset = None;
        self.trim_through(resume_from);
        let start = self.retained_start_offset();
        if resume_from < start {
            self.write_reset(id, start, GapCause::Retention, now);
            self.events.push_back(Event::Gap(GapInfo {
                direction: GapDirection::Outgoing,
                lost_from: resume_from,
                lost_to: start,
                cause: GapCause::Retention,
            }));
            if !self.is_live(id) {
                return false;
            }
        }
        self.write_retained(id, now)
    }

    /// The peer remembers bytes this side never sent, or an offset inside a frame, so this side restarted. Tell it
    /// where the stream starts now, which is the first frame still held, then send those frames.
    ///
    /// A request queued before the first connection is held from offset 0. Neither trimming it against the peer's
    /// offset nor a reset to the end of the stream may drop it, or it would never be answered.
    fn replay_from_held(&mut self, id: ConnectionId, peer_resume_from: u64, now: Millis) -> bool {
        self.offset_awaiting_reset = Some(peer_resume_from);
        let held_from = self.retained_start_offset();
        self.write_reset(id, held_from, GapCause::PeerAhead, now);
        self.events.push_back(Event::Gap(GapInfo {
            direction: GapDirection::Outgoing,
            lost_from: held_from,
            lost_to: peer_resume_from,
            cause: GapCause::PeerAhead,
        }));
        self.is_live(id) && self.write_retained(id, now)
    }

    fn write_reset(&mut self, id: ConnectionId, offset: u64, cause: GapCause, now: Millis) {
        let body = json!({ "cause": cause.as_str() });
        self.write(
            id,
            encode_control_frame(frame_kind::RESET, offset, Some(&body)),
            now,
        );
    }

    /// Queue every frame still kept, all at once. False when the connection was dropped.
    fn write_retained(&mut self, id: ConnectionId, now: Millis) -> bool {
        let retained_byte_count = self.retained_byte_count;
        if let Some(connection) = self.connection(id) {
            connection.replay_end = connection.written_bytes + retained_byte_count;
        }
        let frames: Vec<Bytes> = self
            .retained
            .iter()
            .map(|entry| entry.frame.clone())
            .collect();
        for frame in frames {
            self.write(id, frame, now);
            if !self.is_live(id) {
                return false;
            }
        }
        true
    }

    fn acknowledge(&mut self, id: ConnectionId, offset: u64) {
        if offset > self.send_offset {
            let sent = self.send_offset;
            self.refuse(
                id,
                format!("the peer acknowledged {offset}, past what was sent ({sent})"),
            );
            return;
        }
        // An acknowledgement follows only frames taken on this connection, so the peer has read any reset before
        // them.
        self.offset_awaiting_reset = None;
        self.note_acknowledged(offset);
        self.trim_through(offset);
    }

    fn note_acknowledged(&mut self, offset: u64) {
        self.acknowledged_offset = self.acknowledged_offset.max(offset.min(self.send_offset));
    }

    fn trim_through(&mut self, offset: u64) {
        while self
            .retained
            .front()
            .is_some_and(|first| first.end() <= offset)
        {
            self.drop_oldest_retained();
        }
    }

    fn drop_oldest_retained(&mut self) {
        if let Some(dropped) = self.retained.pop_front() {
            self.retained_byte_count -= dropped.frame.len();
        }
    }

    /// The first offset this side can still send: its oldest held frame, or the stream's end when it holds none.
    fn retained_start_offset(&self) -> u64 {
        self.retained
            .front()
            .map_or(self.send_offset, |first| first.offset)
    }

    fn send_ack(&mut self, id: ConnectionId, now: Millis) {
        if let Some(connection) = self.connection(id) {
            connection.received_since_ack = 0;
        }
        let ack = encode_control_frame(frame_kind::ACK, self.receive_offset, None);
        self.write(id, ack, now);
    }

    /// Tell the peer why, then end the connection. The reason reaches both sides' [`Event::Detached`].
    fn refuse(&mut self, id: ConnectionId, reason: String) {
        if let Some(connection) = self.connection(id) {
            let body = json!({ "reason": reason });
            connection
                .stream
                .write(encode_control_frame(frame_kind::CLOSE, 0, Some(&body)));
            self.end_connection(id, reason, |stream| stream.end(REFUSAL_LINGER));
        }
    }

    fn drop_connection(&mut self, id: ConnectionId, reason: String) {
        self.end_connection(id, reason, |stream| stream.destroy());
    }

    fn end_connection(
        &mut self,
        id: ConnectionId,
        reason: String,
        end: impl FnOnce(&mut dyn LinkStream),
    ) {
        let is_this_one = |connection: &mut Connection| connection.id == id;
        let (mut connection, was_active) = if let Some(active) = self.active.take_if(is_this_one) {
            (active, true)
        } else if let Some(pending) = self.pending.take_if(is_this_one) {
            (pending, false)
        } else {
            return;
        };
        end(&mut *connection.stream);
        self.events
            .push_back(Event::Detached { reason, was_active });
    }
}
