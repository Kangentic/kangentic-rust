//! The relay and the phones at its other end, as `fixtures/record/relay.ts` has them.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};

use kangentic_mobile_bridge_relay::push::wake_channel::{
    DataKey, Sending, WakeChannel, WakeMessage, WakeResult,
};
use kangentic_mobile_bridge_relay::transport::relay_client::RelayClientError;
use kangentic_protocol::crypto::cipher_state::CipherState;
use kangentic_protocol::crypto::handshake::{
    Handshake, PairingInitiatorOptions, SessionHandshakeOptions,
    create_pairing_initiator_handshake, create_session_handshake,
};
use kangentic_protocol::crypto::primitives::{X25519KeyPair, bytes_to_hex};
use kangentic_protocol::crypto::push::{open_push_clear, open_push_envelope};
use kangentic_protocol::crypto::random::SystemRandom;
use kangentic_protocol::crypto::sas::derive_short_authentication_string;
use kangentic_protocol::crypto::secretstream::{
    FrameTag, SecretstreamPair, derive_secretstream_pair,
};
use kangentic_protocol::pairing::confirm::seal_pairing_confirm;
use kangentic_protocol::pairing::qr::PairingQrPayload;
use kangentic_protocol::transport::{
    Connecting, FrameListener, StateListener, Transport, TransportError, TransportState,
    Unsubscribe,
};
use kangentic_protocol::version::PROTOCOL_VERSION;
use kangentic_protocol::wire::framing::decode_message;
use kangentic_protocol::wire::session_frame::{
    SessionFrameKind, unwrap_session_frame, wrap_session_frame,
};
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio::task::yield_now;

use crate::service::Relay;
use crate::session::bridge_session::SessionTransport;
use crate::testing::Log;

const PUSH_KEY: [u8; 32] = [0x55; 32];

pub(super) fn desktop_keys() -> X25519KeyPair {
    X25519KeyPair::from_secret_key([0x11; 32])
}

/// `paired` is the phone that a script pairs.
fn keys_of(name: &str) -> X25519KeyPair {
    X25519KeyPair::from_secret_key(match name {
        "phone-1" => [0x21; 32],
        "phone-2" => [0x22; 32],
        "paired" => [0x23; 32],
        other => panic!("no phone is called {other}"),
    })
}

pub(super) fn paired_id() -> String {
    bytes_to_hex(&keys_of("paired").public_key)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Dialing {
    Opens,
    Fails,
    Waits,
}

impl Dialing {
    pub(super) fn named(name: &str) -> Self {
        match name {
            "opens" => Self::Opens,
            "fails" => Self::Fails,
            "waits" => Self::Waits,
            other => panic!("no dial {other}"),
        }
    }
}

type Frames = BTreeMap<usize, Arc<FrameListener>>;
type States = BTreeMap<usize, Arc<StateListener>>;

struct Inside {
    state: TransportState,
    buffered: usize,
    handshake: Vec<u8>,
    streams: Option<SecretstreamPair>,
    pairing: Option<Handshake>,
    confirms: Option<CipherState>,
    dialed: Option<oneshot::Sender<Dialing>>,
    frames: Frames,
    states: States,
    listeners_so_far: usize,
}

/// One connection, seen from both sides.
pub(super) struct End {
    name: String,
    /// How a dial goes.
    dials: Dialing,
    log: Arc<Log>,
    inside: Arc<Mutex<Inside>>,
}

impl End {
    fn inside(&self) -> MutexGuard<'_, Inside> {
        self.inside.lock().unwrap()
    }

    pub(super) fn set(&self, next: TransportState) {
        let listeners: Vec<_> = {
            let mut inside = self.inside();
            if inside.state == next {
                return;
            }
            inside.state = next;
            inside.states.values().cloned().collect()
        };
        for listener in listeners {
            listener(next);
        }
    }

    pub(super) fn arrives(&self, frame: &[u8]) {
        let listeners: Vec<_> = self.inside().frames.values().cloned().collect();
        for listener in listeners {
            listener(frame);
        }
    }

    /// The dial that waits ends.
    pub(super) fn ends(&self, how: Dialing) {
        let dialed = self.inside().dialed.take();
        if let Some(dialed) = dialed {
            dialed.send(how).ok();
        }
    }

    fn dial_ends(&self, how: Dialing) -> Result<(), TransportError> {
        if how == Dialing::Fails {
            return Err(not_connected());
        }
        self.set(TransportState::Connected);
        Ok(())
    }

    pub(super) fn buffers(&self, bytes: usize) {
        self.inside().buffered = bytes;
    }

    /// The phone answers the desktop's last handshake.
    pub(super) fn answers(&self) {
        let options = SessionHandshakeOptions {
            initiator: false,
            local_static: &keys_of(&self.name),
            remote_static: &desktop_keys().public_key,
            protocol_version: PROTOCOL_VERSION,
        };
        let mut handshake = create_session_handshake(&options, Arc::new(SystemRandom)).unwrap();
        let message = {
            let mut inside = self.inside();
            handshake.read_message(&inside.handshake).unwrap();
            let message = handshake.write_message(&[]).unwrap();
            let chaining_key = handshake.take_finished().unwrap().chaining_key;
            inside.streams = Some(derive_secretstream_pair(&chaining_key, false));
            message
        };
        self.arrives(&wrap_session_frame(SessionFrameKind::Handshake, &message));
    }

    pub(super) fn says(&self, plaintext: &[u8], tag: FrameTag) {
        let sealed = {
            let mut inside = self.inside();
            inside
                .streams
                .as_mut()
                .unwrap()
                .send
                .seal(plaintext, tag)
                .unwrap()
        };
        self.arrives(&wrap_session_frame(SessionFrameKind::Application, &sealed));
    }

    /// The phone read the QR code.
    pub(super) fn scans(&self, code: &PairingQrPayload, name: &str) {
        let options = PairingInitiatorOptions {
            local_static: &keys_of("paired"),
            remote_static: &code.desktop_static_public_key,
            pairing_token: &code.pairing_token,
            protocol_version: PROTOCOL_VERSION,
        };
        let mut handshake =
            create_pairing_initiator_handshake(&options, Arc::new(SystemRandom)).unwrap();
        let message = handshake.write_message(name.as_bytes()).unwrap();
        self.inside().pairing = Some(handshake);
        self.arrives(&message);
    }

    pub(super) fn confirms_pairing(&self) {
        let sealed = seal_pairing_confirm(self.inside().confirms.as_mut().unwrap()).unwrap();
        self.arrives(&sealed);
    }

    /// What the phone shows for the user to compare.
    pub(super) fn digits(&self) -> String {
        let hash = self.inside().pairing.as_ref().unwrap().handshake_hash();
        derive_short_authentication_string(&hash).digits
    }

    fn read(inside: &mut Inside, payload: &[u8]) -> Value {
        let Some(streams) = &mut inside.streams else {
            return json!("nobody there");
        };
        let (tag, plaintext) = streams.receive.open(payload).unwrap();
        if tag == FrameTag::Final {
            json!("goodbye")
        } else if plaintext.len() > 100_000 {
            json!("something large")
        } else {
            serde_json::to_value(decode_message(&plaintext).unwrap()).unwrap()
        }
    }
}

fn not_connected() -> TransportError {
    RelayClientError::NotConnected.into()
}

impl Transport for End {
    fn state(&self) -> TransportState {
        self.inside().state
    }

    fn connect(&self) -> Connecting<'_> {
        self.set(TransportState::Connecting);
        if self.dials == Dialing::Waits {
            let (sender, dialed) = oneshot::channel();
            self.inside().dialed = Some(sender);
            return Box::pin(async { self.dial_ends(dialed.await.unwrap()) });
        }
        let ended = self.dial_ends(self.dials);
        Box::pin(async {
            // Whoever waits for a dial hears of its end a step later, as after an `await`.
            yield_now().await;
            ended
        })
    }

    fn send(&self, frame: &[u8]) -> Result<(), TransportError> {
        let mut inside = self.inside();
        if inside.state != TransportState::Connected {
            return Err(not_connected());
        }
        let sent = if let Some(pairing) = &mut inside.pairing {
            pairing.read_message(frame).unwrap();
            let finished = pairing.take_finished().unwrap();
            inside.confirms = Some(finished.initiator_to_responder);
            json!("the answer to a pairing")
        } else {
            match unwrap_session_frame(frame).unwrap() {
                (SessionFrameKind::Handshake, payload) => {
                    inside.handshake = payload.to_vec();
                    json!("a handshake")
                }
                (SessionFrameKind::Application, payload) => Self::read(&mut inside, payload),
            }
        };
        self.log.note(json!({ "to": self.name, "sent": sent }));
        Ok(())
    }

    fn close(&self) {
        self.log.note(json!({ "closes": self.name }));
        self.set(TransportState::Closed);
    }

    fn on_frame(&self, listener: FrameListener) -> Unsubscribe {
        let mut inside = self.inside();
        inside.listeners_so_far += 1;
        let number = inside.listeners_so_far;
        inside.frames.insert(number, Arc::new(listener));
        let listening = Arc::clone(&self.inside);
        Box::new(move || {
            listening.lock().unwrap().frames.remove(&number);
        })
    }

    fn on_state_change(&self, listener: StateListener) -> Unsubscribe {
        let mut inside = self.inside();
        inside.listeners_so_far += 1;
        let number = inside.listeners_so_far;
        inside.states.insert(number, Arc::new(listener));
        let listening = Arc::clone(&self.inside);
        Box::new(move || {
            listening.lock().unwrap().states.remove(&number);
        })
    }
}

impl SessionTransport for End {
    fn current_dial_id(&self) -> Option<String> {
        None
    }

    fn relay_ping_age_ms(&self) -> Option<i64> {
        None
    }

    fn buffered_amount(&self) -> usize {
        self.inside().buffered
    }

    fn redial(&self, reason: &str) {
        self.log
            .note(json!({ "redials": self.name, "because": reason }));
        self.set(TransportState::Reconnecting);
    }
}

pub(super) struct FakeRelay {
    log: Arc<Log>,
    pub(super) dials: Mutex<Dialing>,
    /// The last connection to each, and `earlier <name>` for the one before.
    ends: Mutex<HashMap<String, Arc<End>>>,
}

impl FakeRelay {
    pub(super) fn new(log: &Arc<Log>) -> Self {
        Self {
            log: Arc::clone(log),
            dials: Mutex::new(Dialing::Opens),
            ends: Mutex::default(),
        }
    }

    pub(super) fn end(&self, name: &str) -> Arc<End> {
        let ends = self.ends.lock().unwrap();
        Arc::clone(
            ends.get(name)
                .unwrap_or_else(|| panic!("nobody dialed {name}")),
        )
    }
}

impl Relay for FakeRelay {
    fn transport(
        &self,
        relay_url: &str,
        slot_id: &str,
        log_label: &str,
    ) -> Arc<dyn SessionTransport> {
        let name = if paired_id().starts_with(log_label) {
            "paired"
        } else {
            log_label
        };
        // Only a pairing's slot is another one each time.
        let slot = if name == "pairing" {
            json!(slot_id.len())
        } else {
            json!(slot_id)
        };
        self.log
            .note(json!({ "makes": name, "over": relay_url, "slot": slot }));
        let end = Arc::new(End {
            name: name.to_owned(),
            dials: *self.dials.lock().unwrap(),
            log: Arc::clone(&self.log),
            inside: Arc::new(Mutex::new(Inside {
                state: TransportState::Idle,
                buffered: 0,
                handshake: Vec::new(),
                streams: None,
                pairing: None,
                confirms: None,
                dialed: None,
                frames: BTreeMap::new(),
                states: BTreeMap::new(),
                listeners_so_far: 0,
            })),
        });
        let mut ends = self.ends.lock().unwrap();
        if let Some(earlier) = ends.insert(name.to_owned(), Arc::clone(&end)) {
            ends.insert(format!("earlier {name}"), earlier);
        }
        drop(ends);
        end
    }
}

/// Expo's server, which hands the message to the phone it is for.
pub(super) struct FakePushes(pub(super) Arc<Log>);

impl WakeChannel for FakePushes {
    fn send(&self, message: WakeMessage) -> Sending {
        let name = message.token.strip_prefix("ExponentPushToken[").unwrap();
        let name = name.strip_suffix(']').unwrap();
        let (phone, blob) = (keys_of(name).public_key, &message.blob);
        #[expect(clippy::cast_precision_loss, reason = "a script lasts minutes")]
        let now = self.0.now() as f64;
        let holds = match message.data_key {
            DataKey::Clear => json!(open_push_clear(&PUSH_KEY, &phone, blob, now).unwrap()),
            DataKey::Envelope => json!(open_push_envelope(&PUSH_KEY, &phone, blob, now).unwrap()),
        };
        self.0.note(json!({
            "wakes": name, "title": message.title, "with": message.data_key.as_str(), "holds": holds,
        }));
        Box::pin(async { Ok(WakeResult::Delivered) })
    }
}
