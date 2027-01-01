//! One phone's session, through the steps `fixtures/record/session.ts` runs the original through.

pub(super) mod edges;
pub(super) mod transport;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use kangentic_activity_tracking::Timers;
use kangentic_protocol::capabilities::verbs::CapabilitySet;
use kangentic_protocol::crypto::handshake::{SessionHandshakeOptions, create_session_handshake};
use kangentic_protocol::crypto::primitives::{X25519KeyPair, hex_to_bytes};
use kangentic_protocol::crypto::random::SystemRandom;
use kangentic_protocol::crypto::secretstream::{
    FrameTag, SecretstreamPair, derive_secretstream_pair,
};
use kangentic_protocol::transport::{
    Connecting, FrameListener, StateListener, Transport, TransportError, TransportState,
    Unsubscribe,
};
use kangentic_protocol::version::PROTOCOL_VERSION;
use kangentic_protocol::wire::framing::decode_message;
use kangentic_protocol::wire::messages::BridgeMessage;
use kangentic_protocol::wire::session_frame::{
    SessionFrameKind, unwrap_session_frame, wrap_session_frame,
};
use serde_json::{Value, json};

use crate::session::bridge_session::{
    BridgeSession, BridgeSessionParts, ResumeOutcome, SendError, SessionEvent, SessionTransport,
};
use crate::testing::{Log, ManualClock, TestBackground, cases};

/// The same text as `noise` of the recorder.
fn noise(length: usize) -> String {
    let mut state = 1_u32;
    (0..length)
        .map(|_| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            char::from(33 + u8::try_from((state >> 16) % 90).unwrap())
        })
        .collect()
}

/// The phone's end, which reads what arrives as soon as it does.
#[derive(Default)]
struct Phone {
    handshakes: Vec<Vec<u8>>,
    streams: Option<SecretstreamPair>,
}

impl Phone {
    fn read(&mut self, payload: &[u8]) -> Value {
        let Some(streams) = &mut self.streams else {
            return json!("nobody there");
        };
        match streams.receive.open(payload) {
            Err(_) => json!("lost"),
            Ok((FrameTag::Final, _)) => json!("goodbye"),
            Ok((_, plaintext)) if plaintext.len() > 4096 => json!("something large"),
            Ok((_, plaintext)) => {
                serde_json::to_value(decode_message(&plaintext).unwrap()).unwrap()
            }
        }
    }
}

struct Wire {
    state: TransportState,
    last_ping: Option<u64>,
    refuses: bool,
    drops_after: Option<i64>,
    phone: Phone,
}

/// The relay between them.
struct ScriptedTransport {
    wire: Mutex<Wire>,
    log: Arc<Log>,
    frames: Mutex<Option<Arc<FrameListener>>>,
    states: Mutex<Option<Arc<StateListener>>>,
}

impl ScriptedTransport {
    fn set_state(&self, next: TransportState) {
        {
            let mut wire = self.wire.lock().unwrap();
            if wire.state == next {
                return;
            }
            wire.state = next;
            if next == TransportState::Connected {
                wire.last_ping = None;
            }
        }
        let listener = self.states.lock().unwrap().clone();
        if let Some(listener) = listener {
            listener(next);
        }
    }

    fn arrives(&self, frame: &[u8]) {
        let listener = self.frames.lock().unwrap().clone();
        if let Some(listener) = listener {
            listener(frame);
        }
    }
}

impl Transport for ScriptedTransport {
    fn state(&self) -> TransportState {
        self.wire.lock().unwrap().state
    }

    fn connect(&self) -> Connecting<'_> {
        Box::pin(async { Ok(()) })
    }

    fn send(&self, frame: &[u8]) -> Result<(), TransportError> {
        let mut wire = self.wire.lock().unwrap();
        if wire.refuses || wire.state != TransportState::Connected {
            return Err("RelayClient.send() called while not connected".into());
        }
        if let Some(left) = &mut wire.drops_after {
            *left -= 1;
            if *left < 0 {
                wire.drops_after = None;
                drop(wire);
                self.set_state(TransportState::Reconnecting);
                return Ok(());
            }
        }
        let entry = match unwrap_session_frame(frame).unwrap() {
            (SessionFrameKind::Handshake, payload) => {
                wire.phone.handshakes.push(payload.to_vec());
                json!({ "handshake": wire.phone.handshakes.len() - 1, "bytes": frame.len() })
            }
            (SessionFrameKind::Application, payload) => json!({ "sent": wire.phone.read(payload) }),
        };
        self.log.note(entry);
        Ok(())
    }

    fn close(&self) {
        self.log.note(json!({ "closed": true }));
        self.set_state(TransportState::Closed);
    }

    fn on_frame(&self, listener: FrameListener) -> Unsubscribe {
        *self.frames.lock().unwrap() = Some(Arc::new(listener));
        Box::new(|| {})
    }

    fn on_state_change(&self, listener: StateListener) -> Unsubscribe {
        *self.states.lock().unwrap() = Some(Arc::new(listener));
        Box::new(|| {})
    }
}

impl SessionTransport for ScriptedTransport {
    fn current_dial_id(&self) -> Option<String> {
        Some("dial".to_owned())
    }

    fn relay_ping_age_ms(&self) -> Option<i64> {
        let wire = self.wire.lock().unwrap();
        let last = wire
            .last_ping
            .filter(|_| wire.state == TransportState::Connected)?;
        i64::try_from(self.log.now() - last).ok()
    }

    fn buffered_amount(&self) -> usize {
        7
    }

    fn redial(&self, reason: &str) {
        self.log.note(json!({ "redial": reason, "force": true }));
        self.set_state(TransportState::Reconnecting);
    }
}

fn entry_of(event: SessionEvent) -> Value {
    let (name, value) = match event {
        SessionEvent::TransportState(state) => ("transportState", json!(state.as_str())),
        SessionEvent::ConnectionState => return json!({ "event": "connectionState" }),
        SessionEvent::Established => return json!({ "event": "established" }),
        SessionEvent::PeerAbsent => return json!({ "event": "peerAbsent" }),
        SessionEvent::RemoteClosed => return json!({ "event": "remoteClosed" }),
        SessionEvent::HandshakeFailed(error) => ("handshakeFailed", json!(error)),
        SessionEvent::FrameRejected(error) if error.contains(" at line ") => {
            ("frameRejected", json!("not JSON"))
        }
        SessionEvent::FrameRejected(error) => ("frameRejected", json!(error)),
        SessionEvent::Message(message) => ("message", serde_json::to_value(message).unwrap()),
        SessionEvent::UnsupportedVerb { request_id, verb } => (
            "unsupportedVerb",
            json!({ "requestId": request_id, "verb": verb }),
        ),
        SessionEvent::ForcedRedial(reason) => ("forcedRedial", json!(reason.as_str())),
        SessionEvent::RekeyHoldReleased {
            frames,
            held_ms,
            reason,
        } => {
            #[expect(clippy::cast_possible_truncation, reason = "whole milliseconds")]
            let held_ms = held_ms as i64;
            let value = json!({ "frames": frames, "heldMs": held_ms, "reason": reason.as_str() });
            ("rekeyHoldReleased", value)
        }
    };
    json!({ "event": name, "value": value })
}

struct Stage {
    log: Arc<Log>,
    clock: Rc<ManualClock>,
    timers: Rc<Timers>,
    background: Rc<TestBackground>,
    transport: Arc<ScriptedTransport>,
    session: Rc<BridgeSession>,
    shown: Rc<RefCell<Value>>,
    desktop_keys: X25519KeyPair,
    phone_keys: X25519KeyPair,
    replies: Vec<Vec<u8>>,
}

fn show(session: &BridgeSession, shown: &RefCell<Value>, log: &Log) {
    let now = json!({
        "shows": session.connection_state().as_str(),
        "link": session.relay_link_state().as_str(),
        "transport": session.transport_state().as_str(),
        "established": session.is_established(),
    });
    if *shown.borrow() != now {
        shown.replace(now.clone());
        log.note(now);
    }
}

fn state_of(name: &Value) -> TransportState {
    TransportState::from_wire(name.as_str().unwrap()).unwrap()
}

impl Stage {
    fn new(start: TransportState) -> Self {
        let log = Arc::new(Log::default());
        let (clock, timers) = ManualClock::with_timers();
        let background = Rc::new(TestBackground::default());
        let transport = Arc::new(ScriptedTransport {
            wire: Mutex::new(Wire {
                state: start,
                last_ping: None,
                refuses: false,
                drops_after: None,
                phone: Phone::default(),
            }),
            log: Arc::clone(&log),
            frames: Mutex::default(),
            states: Mutex::default(),
        });
        let desktop_keys = X25519KeyPair::generate(&SystemRandom).unwrap();
        let phone_keys = X25519KeyPair::generate(&SystemRandom).unwrap();
        let shown = Rc::new(RefCell::new(Value::Null));
        let (event_log, event_shown) = (Arc::clone(&log), Rc::clone(&shown));
        let session = BridgeSession::new(BridgeSessionParts {
            device_id: "phone-1".to_owned(),
            static_key_pair: desktop_keys.clone(),
            remote_static_public_key: phone_keys.public_key,
            capabilities: CapabilitySet::from_names(["read-board"]),
            transport: transport.clone(),
            on_event: Rc::new(move |session, event| {
                event_log.note(entry_of(event));
                show(session, &event_shown, &event_log);
            }),
            timers: Rc::clone(&timers),
            background: background.clone(),
            random: Arc::new(SystemRandom),
            reports: log.clone(),
        });
        Self {
            log,
            clock,
            timers,
            background,
            transport,
            session,
            shown,
            desktop_keys,
            phone_keys,
            replies: Vec::new(),
        }
    }

    fn show(&self) {
        self.background.run();
        show(&self.session, &self.shown, &self.log);
    }

    fn wait(&self, milliseconds: u64) {
        for _ in 0..milliseconds.div_ceil(100) {
            self.log.pass(100);
            self.clock.advance(&self.timers, 100);
            self.show();
        }
    }

    /// The phone answers a handshake and changes its keys.
    fn answer(&self, number: i64) -> Vec<u8> {
        let options = SessionHandshakeOptions {
            initiator: false,
            local_static: &self.phone_keys,
            remote_static: &self.desktop_keys.public_key,
            protocol_version: PROTOCOL_VERSION,
        };
        let mut handshake = create_session_handshake(&options, Arc::new(SystemRandom)).unwrap();
        let phone = &mut self.transport.wire.lock().unwrap().phone;
        let index = match usize::try_from(number) {
            Ok(index) => index,
            Err(_) => phone.handshakes.len() - usize::try_from(-number).unwrap(),
        };
        handshake.read_message(&phone.handshakes[index]).unwrap();
        let message = handshake.write_message(&[]).unwrap();
        let chaining_key = handshake.take_finished().unwrap().chaining_key;
        phone.streams = Some(derive_secretstream_pair(&chaining_key, false));
        wrap_session_frame(SessionFrameKind::Handshake, &message)
    }

    fn says(&self, plaintext: &[u8], tag: FrameTag) {
        let sealed = {
            let phone = &mut self.transport.wire.lock().unwrap().phone;
            let streams = phone.streams.as_mut();
            streams.map(|streams| streams.send.seal(plaintext, tag).unwrap())
        };
        if let Some(sealed) = sealed {
            self.transport
                .arrives(&wrap_session_frame(SessionFrameKind::Application, &sealed));
        }
    }

    fn send(&self, message: &BridgeMessage, shows_length: bool) {
        self.log.note(match self.session.send_message(message) {
            Ok(length) if shows_length => json!({ "sends": length }),
            Ok(_) => json!({ "sends": "something large" }),
            Err(error) => {
                let name = match &error {
                    SendError::Encode(_) => "MessageEncodeError",
                    _ => "Error",
                };
                json!({ "sends": name, "message": error.to_string() })
            }
        });
    }

    fn step(&mut self, what: &str, value: &Value) {
        let number = || value.as_i64().unwrap();
        match what {
            "start" => self.session.start(),
            "wait" => self.wait(value.as_u64().unwrap()),
            "sleeps" => {
                self.log.pass(value.as_u64().unwrap());
                self.clock.sleep(value.as_u64().unwrap());
            }
            "state" => self.transport.set_state(state_of(value)),
            "ping" => self.transport.wire.lock().unwrap().last_ping = Some(self.log.now()),
            "answer" => {
                let reply = self.answer(number());
                self.transport.arrives(&reply);
            }
            "answers-late" => {
                let reply = self.answer(number());
                self.replies.push(reply);
            }
            "reply" => self
                .transport
                .arrives(&self.replies[usize::try_from(number()).unwrap()]),
            "raw" => self
                .transport
                .arrives(&hex_to_bytes(value.as_str().unwrap()).unwrap()),
            "says" => self.says(value.to_string().as_bytes(), FrameTag::Message),
            "says-text" => self.says(value.as_str().unwrap().as_bytes(), FrameTag::Message),
            "says-goodbye" => self.says(&[], FrameTag::Final),
            "send" => self.send(&message_of(value), true),
            "send-large" => {
                let text = noise(usize::try_from(number()).unwrap());
                let message = json!({ "type": "capability-response", "requestId": "large", "ok": false, "error": text });
                self.send(&message_of(&message), false);
            }
            "goodbye" => self.session.send_goodbye(),
            "refuses" => self.transport.wire.lock().unwrap().refuses = number() == 1,
            "drops-after" => self.transport.wire.lock().unwrap().drops_after = Some(number()),
            "resume" => {
                let outcome = self.session.resume_from_sleep("the computer woke up");
                let outcome = match outcome {
                    ResumeOutcome::Redialed => "redialed",
                    ResumeOutcome::Probed => "probed",
                    ResumeOutcome::Skipped => "skipped",
                };
                self.log.note(json!({ "resumed": outcome }));
            }
            "probe" => {
                let probed = self.session.probe_presence_now();
                self.log.note(json!({ "probed": probed }));
            }
            "redial" => self.session.redial_transport("asked for"),
            "dispose" => self.session.dispose(),
            other => panic!("no step is called {other}"),
        }
        self.show();
    }
}

/// A message a script sends. Only these two kinds are in one.
fn message_of(value: &Value) -> BridgeMessage {
    match decode_message(value.to_string().as_bytes()) {
        Ok(BridgeMessage::Heartbeat) => BridgeMessage::Heartbeat,
        Ok(BridgeMessage::CapabilityResponse {
            request_id,
            ok,
            payload,
            error,
            code,
        }) => BridgeMessage::CapabilityResponse {
            request_id,
            ok,
            payload,
            error,
            code,
        },
        // Too long to be read back.
        Err(_) => BridgeMessage::CapabilityResponse {
            request_id: value["requestId"].as_str().unwrap().to_owned(),
            ok: false,
            payload: None,
            error: value["error"].as_str().map(str::to_owned),
            code: None,
        },
        Ok(other) => panic!("a script does not send {other:?}"),
    }
}

/// The keys stay after a goodbye, so the phone can be heard again, and the app has to show it as there.
#[test]
fn a_phone_that_speaks_again_after_its_goodbye_is_announced_as_back() {
    let stage = Stage::new(TransportState::Connected);
    stage.session.start();
    stage.background.run();
    let reply = stage.answer(-1);
    stage.transport.arrives(&reply);
    stage.background.run();
    stage.says(&[], FrameTag::Final);
    stage.background.run();
    let announced = || {
        let entries = stage.log.entries();
        let changes = entries
            .iter()
            .filter(|entry| entry["event"] == "connectionState");
        changes.count()
    };
    let before = announced();
    stage.says(b"{}", FrameTag::Message);
    stage.background.run();
    assert_eq!(announced(), before + 1);
}

#[test]
fn session() {
    for case in cases("session") {
        let mut stage = Stage::new(state_of(&case.argument::<Value>(0)));
        stage.show();
        for step in case.argument::<Vec<Vec<Value>>>(1) {
            let value = step.get(1).unwrap_or(&Value::Null);
            stage.step(step[0].as_str().unwrap(), value);
        }
        let session = &stage.session;
        stage.log.note(json!({
            "dial": session.relay_dial_id(),
            "buffered": session.transport_buffered_bytes(),
        }));
        session.dispose();
        assert_eq!(
            stage.timers.next_deadline(),
            None,
            "a timer outlives its session"
        );
        case.assert_returns(&stage.log.entries());
    }
}
