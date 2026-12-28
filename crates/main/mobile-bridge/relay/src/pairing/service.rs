//! One pairing, from the QR code to the phone's yes.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kangentic_i18n::t;
use kangentic_protocol::capabilities::levels::MobileAccessLevel;
use kangentic_protocol::capabilities::verbs::CapabilityVerb;
use kangentic_protocol::crypto::cipher_state::CipherState;
use kangentic_protocol::crypto::handshake::{
    PairingResponderOptions, create_pairing_responder_handshake,
};
use kangentic_protocol::crypto::primitives::{X25519KeyPair, bytes_to_hex};
use kangentic_protocol::crypto::random::{RandomError, RandomSource};
use kangentic_protocol::crypto::sas::{
    ShortAuthenticationString, derive_short_authentication_string,
};
use kangentic_protocol::pairing::confirm::open_pairing_confirm;
use kangentic_protocol::transport::{Transport, Unsubscribe};
use kangentic_protocol::version::PROTOCOL_VERSION;
use kangentic_protocol::wire::json_value::decode_text;
use kangentic_shared_types::MAX_DEVICE_NAME_LENGTH;
use tokio::runtime::Handle;

use super::token::PairingToken;
use crate::queue::Queue;
use crate::report::{BridgeReport, BridgeReports, Failure};
use crate::timers::Timers;
use kangentic_analytics::js;
use kangentic_analytics::outside::Clock;
use kangentic_analytics::words;

/// What a phone may do once it is paired: everything there is.
pub const DEFAULT_PAIRING_CAPABILITIES: &[CapabilityVerb] = CapabilityVerb::ALL;
/// How long the user has to compare the codes.
pub const SAS_PENDING_TIMEOUT_MS: i64 = 5 * 60 * 1000;
const DEFAULT_DEVICE_NAME: &str = "Paired Device";

/// A name from a phone, fit to show: no control characters, no space around it, and not too long.
#[must_use]
pub fn sanitize_device_name(raw_name: &str) -> String {
    let printable: String = raw_name
        .chars()
        .filter(|character| *character >= ' ' && *character != '\u{7F}')
        .collect();
    match js::trim(&printable) {
        "" => DEFAULT_DEVICE_NAME.to_owned(),
        name => name.chars().take(MAX_DEVICE_NAME_LENGTH).collect(),
    }
}

words! {
    PairingPhase {
        Idle = "idle",
        WaitingForPhone = "waiting-for-phone",
        SasPending = "sas-pending",
        Done = "done",
    }
}

#[derive(Debug, thiserror::Error)]
pub enum PairingError {
    #[error("mintToken() already called for this ceremony")]
    AlreadyMinted,
    #[error("mintToken() must be called before start()")]
    NotMinted,
    #[error("Cannot start a pairing ceremony while phase is \"{0}\"")]
    AlreadyStarted(PairingPhase),
    #[error(transparent)]
    Random(#[from] RandomError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairingEvent {
    /// Both screens show this code now, and the user says on the phone whether they match.
    Sas {
        sas: ShortAuthenticationString,
        phone_static_public_key_hex: String,
    },
    Confirmed {
        device_id: String,
        display_name: String,
    },
    Failed {
        reason: String,
    },
    Cancelled {
        reason: String,
    },
}

/// What a paired phone is enrolled with, as `addOrReplaceDevice` takes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnrolledDevice {
    pub device_id: String,
    pub static_public_key: [u8; 32],
    pub display_name: String,
    pub capabilities: Vec<CapabilityVerb>,
    pub access_level: MobileAccessLevel,
    pub expires_at: Option<String>,
}

/// What a pairing is made with.
pub struct PairingParts {
    /// This computer's key, which the QR code names.
    pub static_key_pair: X25519KeyPair,
    /// Adds the phone to the signed list of paired ones.
    pub enroll: Box<dyn Fn(EnrolledDevice) + Send + Sync>,
    pub on_event: Box<dyn Fn(PairingEvent) + Send + Sync>,
    pub reports: Arc<dyn BridgeReports>,
    pub random: Arc<dyn RandomSource>,
    pub clock: Arc<dyn Clock>,
    pub runtime: Handle,
}

/// The code was sent, and the phone's yes is awaited.
struct SasPending {
    confirm_cipher: CipherState,
    phone_static_public_key: [u8; 32],
}

struct State {
    phase: PairingPhase,
    token: Option<PairingToken>,
    transport: Option<Arc<dyn Transport>>,
    unsubscribe_frame: Option<Unsubscribe>,
    pending: Option<SasPending>,
    phone_device_name: String,
    /// It ended without the phone's yes.
    is_called_off: bool,
    timers: Timers<()>,
}

impl State {
    fn close(&mut self) -> Option<Unsubscribe> {
        self.phase = PairingPhase::Done;
        self.timers.clear_all();
        self.transport = None;
        self.pending = None;
        self.unsubscribe_frame.take()
    }
}

struct Shared {
    parts: PairingParts,
    state: Mutex<State>,
    /// What `on_event` has yet to hear. An event joins it under the lock, so the order is the one the pairing
    /// went through.
    events: Queue<PairingEvent>,
}

/// What a frame leads to. It is carried out once the lock is free, because the transport may hand over the
/// phone's next frame inside `send`.
enum Next {
    Nothing,
    Fail(String),
    SendResponse {
        transport: Arc<dyn Transport>,
        response: Vec<u8>,
        event: PairingEvent,
    },
    Enroll(EnrolledDevice, Option<Unsubscribe>),
}

/// One pairing. A second one needs a service of its own.
///
/// A frame that does not prove the token is ignored, because anyone who knows the relay's slot can send
/// one. It costs the real phone nothing.
pub struct PairingService(Arc<Shared>);

impl PairingService {
    #[must_use]
    pub fn new(parts: PairingParts) -> Self {
        let state = State {
            phase: PairingPhase::Idle,
            token: None,
            transport: None,
            unsubscribe_frame: None,
            pending: None,
            phone_device_name: DEFAULT_DEVICE_NAME.to_owned(),
            is_called_off: false,
            timers: Timers::new(parts.runtime.clone()),
        };
        Self(Arc::new(Shared {
            parts,
            state: Mutex::new(state),
            events: Queue::default(),
        }))
    }

    /// Makes the token for the QR code.
    ///
    /// # Errors
    /// At a second call, or when the system has no random bytes.
    pub fn mint_token(&self) -> Result<PairingToken, PairingError> {
        let mut state = self.0.state();
        if state.token.is_some() {
            return Err(PairingError::AlreadyMinted);
        }
        let token = PairingToken::mint(&*self.0.parts.random, self.0.parts.clock.now())?;
        state.token = Some(token.clone());
        Ok(token)
    }

    /// Waits for the phone on `transport`, until the token is too old.
    ///
    /// # Errors
    /// Before [`Self::mint_token`], and at a second call.
    pub fn start(&self, transport: Arc<dyn Transport>) -> Result<(), PairingError> {
        {
            let mut state = self.0.state();
            let expires_at = state
                .token
                .as_ref()
                .ok_or(PairingError::NotMinted)?
                .expires_at;
            if state.phase != PairingPhase::Idle {
                return Err(PairingError::AlreadyStarted(state.phase));
            }
            state.phase = PairingPhase::WaitingForPhone;
            state.transport = Some(Arc::clone(&transport));
            let token_time_left = (expires_at - self.0.parts.clock.now()).max(0);
            Shared::arm_phase_timer(&self.0, &mut state, token_time_left);
        }
        let shared = Arc::downgrade(&self.0);
        let unsubscribe = transport.on_frame(Box::new(move |frame| {
            if let Some(shared) = shared.upgrade() {
                Shared::on_frame(&shared, frame);
            }
        }));
        let mut state = self.0.state();
        if state.phase == PairingPhase::Done {
            drop(state);
            unsubscribe();
        } else {
            state.unsubscribe_frame = Some(unsubscribe);
        }
        Ok(())
    }

    /// Ends the pairing. Nothing happens once it is over.
    pub fn cancel(&self, reason: Option<&str>) {
        let reason = reason.unwrap_or("Cancelled by user").to_owned();
        self.0.end(PairingEvent::Cancelled { reason });
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn arm_phase_timer(shared: &Arc<Self>, state: &mut State, delay_ms: i64) {
        let reason = t!("Timed out waiting for your phone. Pair again.");
        let shared = Arc::downgrade(shared);
        state.timers.arm((), delay_ms, move |timer| {
            let Some(shared) = shared.upgrade() else {
                return;
            };
            let counts = shared.state().timers.take(&(), timer);
            if counts {
                shared.end(PairingEvent::Failed { reason });
            }
        });
    }

    fn on_frame(shared: &Arc<Self>, frame: &[u8]) {
        let next = {
            let mut state = shared.state();
            match state.phase {
                PairingPhase::WaitingForPhone => Self::first_message(shared, &mut state, frame),
                PairingPhase::SasPending => Self::confirm_frame(&mut state, frame),
                PairingPhase::Idle | PairingPhase::Done => Next::Nothing,
            }
        };
        match next {
            Next::Nothing => {}
            Next::Fail(reason) => shared.end(PairingEvent::Failed { reason }),
            Next::SendResponse {
                transport,
                response,
                event,
            } => {
                if transport.send(&response).is_err() {
                    let reason = t!("Pairing handshake failed while sending the response");
                    shared.end(PairingEvent::Failed { reason });
                } else {
                    // A code nobody waits for any more must not come up after a cancel.
                    let state = shared.state();
                    if !state.is_called_off {
                        shared.events.push(event);
                    }
                    drop(state);
                    shared.tell();
                }
            }
            Next::Enroll(device, unsubscribe) => {
                let event = PairingEvent::Confirmed {
                    device_id: device.device_id.clone(),
                    display_name: device.display_name.clone(),
                };
                (shared.parts.enroll)(device);
                shared.events.push(event);
                shared.tell_end(unsubscribe);
            }
        }
    }

    fn first_message(shared: &Arc<Self>, state: &mut State, frame: &[u8]) -> Next {
        let parts = &shared.parts;
        let (Some(token), Some(transport)) = (&mut state.token, &state.transport) else {
            return Next::Nothing;
        };
        if !token.is_valid(parts.clock.now()) {
            return Next::Fail(t!("Pairing token expired or already used"));
        }
        let options = PairingResponderOptions {
            local_static: &parts.static_key_pair,
            pairing_token: &token.token,
            protocol_version: PROTOCOL_VERSION,
        };
        // Each frame gets a handshake of its own, so a bad one spoils nothing.
        let attempt = create_pairing_responder_handshake(&options, Arc::clone(&parts.random));
        let Ok(mut attempt) = attempt else {
            return Next::Nothing;
        };
        let Ok(payload) = attempt.read_message(frame) else {
            return Next::Nothing;
        };
        token.consumed = true;
        let transport = Arc::clone(transport);
        state.phone_device_name = sanitize_device_name(&decode_text(&payload));

        let response = match attempt.write_message(&[]) {
            Ok(response) => response,
            Err(error) => {
                let failure = Failure::of(&error);
                parts
                    .reports
                    .report(BridgeReport::at("pairing_write", failure));
                return Next::Fail(t!("Pairing handshake failed to construct the response"));
            }
        };
        let Some(phone_static_public_key) = attempt.remote_static_key() else {
            return Next::Fail(t!("Pairing handshake did not yield the phone identity key"));
        };
        let handshake_hash = attempt.handshake_hash();
        let Some(finished) = attempt.take_finished() else {
            return Next::Fail(t!(
                "Pairing handshake did not complete after the expected messages"
            ));
        };
        state.pending = Some(SasPending {
            confirm_cipher: finished.initiator_to_responder,
            phone_static_public_key,
        });
        state.phase = PairingPhase::SasPending;
        Self::arm_phase_timer(shared, state, SAS_PENDING_TIMEOUT_MS);
        Next::SendResponse {
            transport,
            response,
            event: PairingEvent::Sas {
                sas: derive_short_authentication_string(&handshake_hash),
                phone_static_public_key_hex: bytes_to_hex(&phone_static_public_key),
            },
        }
    }

    fn confirm_frame(state: &mut State, frame: &[u8]) -> Next {
        let Some(pending) = &mut state.pending else {
            return Next::Nothing;
        };
        if !open_pairing_confirm(&mut pending.confirm_cipher, frame) {
            return Next::Nothing;
        }
        let static_public_key = pending.phone_static_public_key;
        let device = EnrolledDevice {
            device_id: bytes_to_hex(&static_public_key),
            static_public_key,
            display_name: state.phone_device_name.clone(),
            capabilities: DEFAULT_PAIRING_CAPABILITIES.to_vec(),
            access_level: MobileAccessLevel::Full,
            expires_at: None,
        };
        // Over from here on, so that a cancel that comes now does not deny an enrolled phone.
        Next::Enroll(device, state.close())
    }

    /// Ends the pairing once, and tells of it.
    fn end(&self, event: PairingEvent) {
        let unsubscribe = {
            let mut state = self.state();
            if state.phase == PairingPhase::Done {
                return;
            }
            state.is_called_off = true;
            self.events.push(event);
            state.close()
        };
        self.tell_end(unsubscribe);
    }

    fn tell(&self) {
        self.events.drain(|event| (self.parts.on_event)(event));
    }

    fn tell_end(&self, unsubscribe: Option<Unsubscribe>) {
        self.tell();
        if let Some(unsubscribe) = unsubscribe {
            unsubscribe();
        }
    }
}
