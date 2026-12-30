//! The endpoint, against the original run through the same scripts (`fixtures/endpoint-script.ts`).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use indexmap::IndexMap;
use kangentic_port_fixtures::load;
use kangentic_remote_link::Millis;
use kangentic_remote_link::protocol::frame_codec::{encode_frame, frame_kind};
use kangentic_remote_link::protocol::resume_endpoint::{
    ConnectionId, EndpointLimits, EndpointOptions, Event, GapDirection, LinkStream, PeerHello,
    ProtocolRange, ResumeEndpoint, Role,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};

#[derive(Default)]
struct Pipe {
    written: Vec<String>,
    queue: Vec<Bytes>,
    closed: bool,
    destroy_after: Option<Duration>,
}

#[derive(Clone, Default)]
struct FakeStream(Arc<Mutex<Pipe>>);

impl FakeStream {
    fn with<T>(&self, action: impl FnOnce(&mut Pipe) -> T) -> T {
        action(&mut self.0.lock().unwrap())
    }
}

impl LinkStream for FakeStream {
    fn write(&mut self, bytes: Bytes) {
        let offset = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
        let line = format!(
            "{} @{offset} +{} #{:x}",
            bytes[4],
            bytes.len(),
            crc32fast::hash(&bytes)
        );
        self.with(|pipe| {
            pipe.written.push(line);
            pipe.queue.push(bytes);
        });
    }

    fn queued_bytes(&self) -> usize {
        self.with(|pipe| pipe.queue.iter().map(Bytes::len).sum())
    }

    fn end(&mut self, destroy_after: Duration) {
        self.with(|pipe| {
            pipe.written.push("end".to_owned());
            pipe.destroy_after = Some(destroy_after);
        });
    }

    fn destroy(&mut self) {
        self.with(|pipe| {
            pipe.written.push("destroy".to_owned());
            pipe.closed = true;
        });
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SideOptions {
    role: String,
    protocol: Option<Range>,
    identity: Option<Map<String, Value>>,
    vet: Option<String>,
    #[serde(default)]
    limits: Limits,
}

#[derive(Deserialize)]
struct Range {
    min: i64,
    max: i64,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Limits {
    retain_limit_bytes: Option<usize>,
    ack_every_bytes: Option<u64>,
    ack_interval_ms: Option<Millis>,
    heartbeat_ms: Option<Millis>,
    dead_after_ms: Option<Millis>,
    max_writable_bytes: Option<usize>,
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Step {
    Send {
        side: String,
        json: Value,
        bytes: Option<usize>,
        fill: Option<u8>,
    },
    Connect {
        first: String,
        second: String,
    },
    Dial {
        side: String,
    },
    Deliver {
        wire: Option<usize>,
        from: Option<String>,
        drop: Option<usize>,
        only_chunks: Option<usize>,
    },
    Frame {
        wire: usize,
        to: String,
        kind: u8,
        offset: u64,
        #[serde(default, deserialize_with = "present")]
        json: Option<Value>,
        bytes: Option<usize>,
    },
    Bytes {
        wire: usize,
        to: String,
        hex: String,
    },
    StreamEvent {
        wire: usize,
        to: String,
        event: String,
    },
    Advance {
        ms: Millis,
    },
    Detach {
        side: String,
        reason: String,
    },
    BeginNewStream {
        side: String,
    },
    Stats {
        side: String,
    },
}

fn present<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

struct Side {
    endpoint: ResumeEndpoint,
    vet: Option<String>,
    last_peer: Option<Value>,
    told: Vec<Value>,
}

impl Side {
    fn new(name: &str, options: SideOptions) -> Self {
        let defaults = EndpointLimits::default();
        let limits = options.limits;
        let limits = EndpointLimits {
            retain_limit_bytes: limits
                .retain_limit_bytes
                .unwrap_or(defaults.retain_limit_bytes),
            ack_every_bytes: limits.ack_every_bytes.unwrap_or(defaults.ack_every_bytes),
            ack_interval_ms: limits.ack_interval_ms.unwrap_or(defaults.ack_interval_ms),
            heartbeat_ms: limits.heartbeat_ms.unwrap_or(defaults.heartbeat_ms),
            dead_after_ms: limits.dead_after_ms.unwrap_or(defaults.dead_after_ms),
            max_writable_bytes: limits
                .max_writable_bytes
                .unwrap_or(defaults.max_writable_bytes),
        };
        let protocol = options.protocol.unwrap_or(Range { min: 1, max: 1 });
        let named = || Map::from_iter([("name".to_owned(), Value::from(name))]);
        Self {
            endpoint: ResumeEndpoint::new(EndpointOptions {
                role: if options.role == "link" {
                    Role::Link
                } else {
                    Role::Helper
                },
                protocol: ProtocolRange {
                    min: protocol.min,
                    max: protocol.max,
                },
                identity: options.identity.unwrap_or_else(named),
                vets_peers: options.vet.is_some(),
                limits,
            }),
            vet: options.vet,
            last_peer: None,
            told: Vec::new(),
        }
    }

    /// Take what the endpoint has to tell, as the original's handlers do.
    fn drain(&mut self, now: Millis) {
        while let Some(event) = self.endpoint.next_event(now) {
            let told = match event {
                Event::Message { json, raw } => {
                    if let Some(ask) = json.as_ref().and_then(|json| json.get("ask")) {
                        self.endpoint
                            .send(&json!({ "answer": ask }), &[], now)
                            .unwrap();
                    }
                    let raw = format!("+{} #{:x}", raw.len(), crc32fast::hash(&raw));
                    match json {
                        Some(json) => json!({ "message": json, "raw": raw }),
                        None => json!({ "raw": raw }),
                    }
                }
                Event::Vet(peer) => {
                    self.told.push(json!({ "vet": peer_json(&peer) }));
                    let refuse = self.vet.as_deref() == Some("refuse");
                    if self.vet.as_deref() == Some("newBoot") {
                        let name = peer.identity.get("name").cloned();
                        if self.last_peer.is_some() && self.last_peer != name {
                            self.endpoint.begin_new_stream();
                        }
                        self.last_peer = name;
                    }
                    let refusal = refuse.then(|| "another installation owns this host".to_owned());
                    self.endpoint.answer_vet(refusal, now);
                    continue;
                }
                Event::Attached {
                    protocol_version,
                    peer,
                } => json!({ "attached": protocol_version, "peer": peer_json(&peer) }),
                Event::Detached { reason, was_active } => {
                    let reason = match reason.split_once("does not parse: ") {
                        Some((before, _)) => format!("{before}does not parse: ..."),
                        None => reason,
                    };
                    json!({ "detached": reason, "wasActive": was_active })
                }
                Event::Gap(gap) => json!({ "gap": {
                    "direction": if gap.direction == GapDirection::Incoming { "incoming" } else { "outgoing" },
                    "lostFrom": gap.lost_from,
                    "lostTo": gap.lost_to,
                    "cause": gap.cause.as_str(),
                } }),
                Event::ProtocolFault(error) => json!({ "fault": error.code.as_str() }),
            };
            self.told.push(told);
        }
    }
}

fn peer_json(peer: &PeerHello) -> Value {
    json!({
        "protocol": { "min": peer.protocol.min, "max": peer.protocol.max },
        "role": peer.role.as_str(),
        "identity": peer.identity,
    })
}

struct End {
    stream: FakeStream,
    connection: ConnectionId,
}

enum Timer {
    Tick {
        side: String,
        connection: ConnectionId,
    },
    Destroy(FakeStream),
}

struct World {
    now: Millis,
    sides: IndexMap<String, Side>,
    wires: Vec<IndexMap<String, End>>,
    /// When, and in the order they were set.
    timers: Vec<(Millis, Timer)>,
}

impl World {
    fn new(options: IndexMap<String, SideOptions>) -> Self {
        Self {
            now: 1_000_000,
            sides: options
                .into_iter()
                .map(|(name, options)| (name.clone(), Side::new(&name, options)))
                .collect(),
            wires: Vec::new(),
            timers: Vec::new(),
        }
    }

    fn side(&mut self, name: &str, action: impl FnOnce(&mut ResumeEndpoint, Millis)) {
        let now = self.now;
        let side = &mut self.sides[name];
        action(&mut side.endpoint, now);
        side.drain(now);
    }

    fn attach(&mut self, wire: usize, name: &str) {
        let stream = FakeStream::default();
        let mut connection = None;
        let given = stream.clone();
        self.side(name, |endpoint, now| {
            connection = Some(endpoint.attach(Box::new(given), now));
        });
        let connection = connection.unwrap();
        self.wires[wire].insert(name.to_owned(), End { stream, connection });
        let due = self.now + self.tick_interval(name);
        self.timers.push((
            due,
            Timer::Tick {
                side: name.to_owned(),
                connection,
            },
        ));
    }

    fn tick_interval(&self, name: &str) -> Millis {
        let interval = self.sides[name].endpoint.limits().tick_interval();
        u64::try_from(interval.as_millis()).unwrap()
    }

    fn receive(&mut self, wire: usize, to: &str, chunk: &[u8]) {
        let connection = self.wires[wire][to].connection;
        self.side(to, |endpoint, _| endpoint.receive(connection, chunk));
        self.note_lingering();
    }

    /// A refused connection is cut later, which the original does with a timer.
    fn note_lingering(&mut self) {
        for end in self.wires.iter().flat_map(IndexMap::values) {
            if let Some(after) = end.stream.with(|pipe| pipe.destroy_after.take()) {
                let due = self.now + u64::try_from(after.as_millis()).unwrap();
                self.timers.push((due, Timer::Destroy(end.stream.clone())));
            }
        }
    }

    fn advance(&mut self, ms: Millis) {
        let until = self.now + ms;
        loop {
            let next = (0..self.timers.len()).min_by_key(|index| self.timers[*index].0);
            let Some(index) = next.filter(|index| self.timers[*index].0 <= until) else {
                break;
            };
            self.now = self.timers[index].0;
            match &self.timers[index].1 {
                Timer::Destroy(stream) => {
                    stream.clone().destroy();
                    self.timers.remove(index);
                }
                Timer::Tick { side, connection } => {
                    let (side, connection) = (side.clone(), *connection);
                    self.timers[index].0 += self.tick_interval(&side);
                    self.side(&side, |endpoint, now| endpoint.tick(connection, now));
                }
            }
        }
        self.now = until;
    }

    fn deliver(
        &mut self,
        wire: Option<usize>,
        from: Option<&str>,
        mut to_drop: usize,
        mut chunks_left: usize,
    ) {
        let mut moved = true;
        while moved {
            moved = false;
            for index in 0..self.wires.len() {
                if wire.is_some_and(|wire| wire != index) {
                    continue;
                }
                let names: Vec<String> = self.wires[index].keys().cloned().collect();
                let other_of = |name: &String| names.iter().find(|other| *other != name);
                for name in &names {
                    let chunks = self.wires[index][name]
                        .stream
                        .with(|pipe| std::mem::take(&mut pipe.queue));
                    for mut chunk in chunks {
                        moved = true;
                        if from == Some(name) {
                            let cut = to_drop.min(chunk.len());
                            chunk = chunk.slice(cut..);
                            to_drop -= cut;
                            if chunks_left == 0 {
                                continue;
                            }
                            chunks_left -= 1;
                        }
                        let Some(to) = other_of(name).filter(|_| !chunk.is_empty()) else {
                            continue;
                        };
                        if !self.wires[index][to].stream.with(|pipe| pipe.closed) {
                            self.receive(index, to, &chunk);
                        }
                    }
                }
                for name in &names {
                    let Some(other) = other_of(name) else {
                        continue;
                    };
                    let is_closed =
                        |name: &String| self.wires[index][name].stream.with(|pipe| pipe.closed);
                    if is_closed(name) && !is_closed(other) {
                        moved = true;
                        self.wires[index][other]
                            .stream
                            .with(|pipe| pipe.closed = true);
                        let connection = self.wires[index][other].connection;
                        self.side(other, |endpoint, _| endpoint.stream_closed(connection));
                    }
                }
            }
        }
    }

    fn run(&mut self, step: Step) {
        match step {
            Step::Send {
                side,
                json,
                bytes,
                fill,
            } => {
                let raw = vec![fill.unwrap_or_default(); bytes.unwrap_or_default()];
                self.side(&side, |endpoint, now| {
                    endpoint.send(&json, &raw, now).unwrap()
                });
            }
            Step::Connect { first, second } => {
                self.wires.push(IndexMap::new());
                self.attach(self.wires.len() - 1, &first);
                self.attach(self.wires.len() - 1, &second);
            }
            Step::Dial { side } => {
                self.wires.push(IndexMap::new());
                self.attach(self.wires.len() - 1, &side);
            }
            Step::Deliver {
                wire,
                from,
                drop,
                only_chunks,
            } => self.deliver(
                wire,
                from.as_deref(),
                drop.unwrap_or_default(),
                only_chunks.unwrap_or(usize::MAX),
            ),
            Step::Frame {
                wire,
                to,
                kind,
                offset,
                json,
                bytes,
            } => {
                let raw = vec![0; bytes.unwrap_or_default()];
                let frame = encode_frame(kind, offset, json.as_ref(), &raw).unwrap();
                self.receive(wire, &to, &frame);
            }
            Step::Bytes { wire, to, hex } => {
                let bytes: Vec<u8> = (0..hex.len())
                    .step_by(2)
                    .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
                    .collect();
                self.receive(wire, &to, &bytes);
            }
            Step::StreamEvent { wire, to, event } => {
                let connection = self.wires[wire][&to].connection;
                self.side(&to, |endpoint, _| match event.as_str() {
                    "end" => endpoint.stream_ended(connection),
                    "close" => endpoint.stream_closed(connection),
                    _ => endpoint.stream_failed(connection, "read ECONNRESET"),
                });
            }
            Step::Advance { ms } => self.advance(ms),
            Step::Detach { side, reason } => {
                self.side(&side, |endpoint, _| endpoint.detach(&reason))
            }
            Step::BeginNewStream { side } => {
                self.side(&side, |endpoint, _| endpoint.begin_new_stream())
            }
            Step::Stats { side } => {
                let side = &mut self.sides[&side];
                let stats = side.endpoint.stats();
                side.told.push(json!({
                    "stats": {
                        "sendOffset": stats.send_offset,
                        "acknowledgedOffset": stats.acknowledged_offset,
                        "receiveOffset": stats.receive_offset,
                        "retainedBytes": stats.retained_bytes,
                        "retainedFrames": stats.retained_frames,
                    },
                    "connected": side.endpoint.connected(),
                }));
            }
        }
    }

    fn outcome(&self) -> Value {
        let told: Map<String, Value> = self
            .sides
            .iter()
            .map(|(name, side)| (name.clone(), side.told.clone().into()))
            .collect();
        let written: Vec<Value> = self
            .wires
            .iter()
            .map(|wire| {
                wire.iter()
                    .map(|(name, end)| {
                        (
                            name.clone(),
                            end.stream.with(|pipe| pipe.written.clone()).into(),
                        )
                    })
                    .collect::<Map<String, Value>>()
                    .into()
            })
            .collect();
        json!({ "told": told, "written": written })
    }
}

#[test]
fn does_what_the_original_does() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "endpoint-script") {
        let mut world = World::new(case.argument(0));
        for step in case.argument::<Vec<Step>>(1) {
            world.run(step);
        }
        case.assert_returns(&world.outcome());
    }
}

/// A buffer near the retention limit, replayed at once onto a stream that has not drained a byte.
#[test]
fn keeps_a_connection_it_replays_everything_onto() {
    let options = SideOptions {
        role: "link".to_owned(),
        protocol: None,
        identity: None,
        vet: None,
        limits: Limits::default(),
    };
    let mut link = Side::new("link", options).endpoint;
    let raw = vec![0; 1024 * 1024];
    for index in 0..20 {
        link.send(&json!({ "n": index }), &raw, 0).unwrap();
    }
    let stream = FakeStream::default();
    let connection = link.attach(Box::new(stream.clone()), 0);
    let hello = json!({ "protocol": { "min": 1, "max": 1 }, "role": "helper", "identity": {} });
    link.receive(
        connection,
        &encode_frame(frame_kind::HELLO, 0, Some(&hello), &[]).unwrap(),
    );
    while link.next_event(0).is_some() {}
    assert!(link.connected());
    assert!(stream.queued_bytes() > EndpointLimits::default().max_writable_bytes);

    // A stall after that still ends it, and every frame is kept for the next connection.
    let mut sent = 20;
    while link.connected() && sent < 60 {
        link.send(&json!({ "n": sent }), &raw, 0).unwrap();
        sent += 1;
    }
    assert!(!link.connected());
    assert!(link.stats().retained_bytes <= EndpointLimits::default().retain_limit_bytes);
}

/// A stream whose queue holds what the test says, whatever is written to it.
#[derive(Clone, Default)]
struct Stuck {
    queued: Arc<Mutex<usize>>,
    ended: Arc<Mutex<bool>>,
}

impl Stuck {
    /// From now on nothing drains.
    fn stops_draining(&self) {
        *self.queued.lock().unwrap() = 100_000;
    }
}

impl LinkStream for Stuck {
    fn write(&mut self, _bytes: Bytes) {}

    fn queued_bytes(&self) -> usize {
        *self.queued.lock().unwrap()
    }

    fn end(&mut self, _destroy_after: Duration) {
        *self.ended.lock().unwrap() = true;
    }

    fn destroy(&mut self) {
        *self.ended.lock().unwrap() = true;
    }
}

fn endpoint(role: Role, vets_peers: bool, retain_limit_bytes: usize) -> ResumeEndpoint {
    ResumeEndpoint::new(EndpointOptions {
        role,
        protocol: ProtocolRange { min: 1, max: 1 },
        identity: Map::new(),
        vets_peers,
        limits: EndpointLimits {
            retain_limit_bytes,
            max_writable_bytes: 1000,
            ack_every_bytes: 1_000_000,
            ..EndpointLimits::default()
        },
    })
}

fn hello(endpoint: &mut ResumeEndpoint, id: ConnectionId, role: &str) {
    let body = json!({ "protocol": { "min": 1, "max": 1 }, "role": role, "identity": {} });
    let frame = encode_frame(frame_kind::HELLO, 0, Some(&body), &[]).unwrap();
    endpoint.receive(id, &frame);
}

fn drain(endpoint: &mut ResumeEndpoint) -> Vec<Event> {
    std::iter::from_fn(|| endpoint.next_event(0)).collect()
}

fn attached(events: &[Event]) -> bool {
    events
        .iter()
        .any(|event| matches!(event, Event::Attached { .. }))
}

/// Nothing a peer sends counts before its owner has said yes to it.
#[test]
fn nothing_is_taken_from_a_peer_until_it_is_let_in() {
    let mut helper = endpoint(Role::Helper, true, usize::MAX);
    helper.answer_vet(None, 0);
    assert!(drain(&mut helper).is_empty());
    let id = helper.attach(Box::new(Stuck::default()), 0);
    hello(&mut helper, id, "link");
    let message = encode_frame(frame_kind::MESSAGE, 0, Some(&json!({ "n": 1 })), &[]).unwrap();
    helper.receive(id, &message);
    assert!(matches!(drain(&mut helper).as_slice(), [Event::Vet(_)]));
    helper.answer_vet(None, 0);
    let after = drain(&mut helper);
    assert!(
        matches!(
            after.as_slice(),
            [Event::Attached { .. }, Event::Message { .. }]
        ),
        "{}",
        after.len()
    );
}

/// The yes or no for a connection that a newer one replaced is for nobody.
#[test]
fn an_answer_for_a_connection_that_was_replaced_touches_no_other() {
    for refusal in [None, Some("another installation".to_owned())] {
        let mut helper = endpoint(Role::Helper, true, usize::MAX);
        let first = helper.attach(Box::new(Stuck::default()), 0);
        hello(&mut helper, first, "link");
        drain(&mut helper);
        let newer = Stuck::default();
        helper.attach(Box::new(newer.clone()), 0);
        helper.answer_vet(refusal, 0);
        assert!(!attached(&drain(&mut helper)));
        assert!(!helper.connected());
        assert!(!*newer.ended.lock().unwrap());
    }
}

/// A connection that stops draining is let go wherever that shows, so the next one can be resumed.
#[test]
fn a_connection_that_stops_draining_is_dropped_at_each_write() {
    // As an acknowledgement is written.
    let mut link = endpoint(Role::Link, false, usize::MAX);
    let stream = Stuck::default();
    let id = link.attach(Box::new(stream.clone()), 0);
    hello(&mut link, id, "helper");
    let message = encode_frame(frame_kind::MESSAGE, 0, Some(&json!({ "n": 1 })), &[]).unwrap();
    link.receive(id, &message);
    drain(&mut link);
    stream.stops_draining();
    link.tick(id, 1);
    assert!(!link.connected());

    // As a reset is written, for what is no longer kept, and as the kept frames are.
    for retain_limit_bytes in [1, usize::MAX] {
        let mut link = endpoint(Role::Link, false, retain_limit_bytes);
        for n in 0..3 {
            link.send(&json!({ "n": n }), &[], 0).unwrap();
        }
        let stream = Stuck::default();
        let id = link.attach(Box::new(stream.clone()), 0);
        stream.stops_draining();
        hello(&mut link, id, "helper");
        assert!(!attached(&drain(&mut link)), "{retain_limit_bytes}");
        assert!(!link.connected());
    }
}
