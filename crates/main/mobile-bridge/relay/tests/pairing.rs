//! Pairing a phone, with the cases of the original's own tests. A handshake is random, so it has no
//! recording.

use crate::common;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use common::{FakeClock, KeptReports, START, cases, wait};
use kangentic_analytics::outside::Clock;
use kangentic_mobile_bridge_relay::pairing::service::{
    DEFAULT_PAIRING_CAPABILITIES, EnrolledDevice, PairingEvent, PairingParts, PairingService,
    SAS_PENDING_TIMEOUT_MS, sanitize_device_name,
};
use kangentic_mobile_bridge_relay::pairing::token::{PAIRING_TOKEN_TTL_MS, PairingToken};
use kangentic_protocol::capabilities::levels::MobileAccessLevel;
use kangentic_protocol::capabilities::verbs::CapabilityVerb;
use kangentic_protocol::crypto::cipher_state::CipherState;
use kangentic_protocol::crypto::handshake::{
    Handshake, PairingInitiatorOptions, create_pairing_initiator_handshake,
};
use kangentic_protocol::crypto::primitives::{X25519KeyPair, bytes_to_hex};
use kangentic_protocol::crypto::random::{RandomError, RandomSource, SystemRandom};
use kangentic_protocol::crypto::sas::derive_short_authentication_string;
use kangentic_protocol::pairing::confirm::seal_pairing_confirm;
use kangentic_protocol::transport::{
    Connecting, FrameListener, StateListener, Transport, TransportError, TransportState,
    Unsubscribe,
};
use kangentic_protocol::version::PROTOCOL_VERSION;
use tokio::runtime::Handle;

/// Who listens at one end of the line.
#[derive(Default)]
struct Listeners {
    next: AtomicUsize,
    all: Mutex<Vec<(usize, Arc<FrameListener>)>>,
}

impl Listeners {
    fn hear(&self, frame: &[u8]) {
        let all = self.all.lock().unwrap().clone();
        for (_, listener) in all {
            listener(frame);
        }
    }

    fn count(&self) -> usize {
        self.all.lock().unwrap().len()
    }
}

/// One end of a line that carries each frame at once, inside `send`.
struct LineEnd {
    here: Arc<Listeners>,
    there: Arc<Listeners>,
    fails: bool,
    /// A frame that arrives here while the next one is being sent.
    arrives_during_send: Mutex<Option<Vec<u8>>>,
}

impl Transport for LineEnd {
    fn state(&self) -> TransportState {
        TransportState::Connected
    }

    fn connect(&self) -> Connecting<'_> {
        Box::pin(async { Ok(()) })
    }

    fn send(&self, frame: &[u8]) -> Result<(), TransportError> {
        if self.fails {
            return Err("RelayClient.send() called while not connected".into());
        }
        let arriving = self.arrives_during_send.lock().unwrap().take();
        if let Some(arriving) = arriving {
            self.here.hear(&arriving);
        }
        self.there.hear(frame);
        Ok(())
    }

    fn close(&self) {}

    fn on_frame(&self, listener: FrameListener) -> Unsubscribe {
        let id = self.here.next.fetch_add(1, Ordering::SeqCst);
        self.here.all.lock().unwrap().push((id, Arc::new(listener)));
        let here = Arc::clone(&self.here);
        Box::new(move || {
            here.all
                .lock()
                .unwrap()
                .retain(|(listener, _)| *listener != id)
        })
    }

    fn on_state_change(&self, _listener: StateListener) -> Unsubscribe {
        Box::new(|| {})
    }
}

/// A pairing on this computer, and the phone's end of the line to it.
struct Desktop {
    service: Arc<PairingService>,
    static_public_key: [u8; 32],
    events: Arc<Mutex<Vec<PairingEvent>>>,
    enrolled: Arc<Mutex<Vec<EnrolledDevice>>>,
    clock: Arc<FakeClock>,
    here: Arc<LineEnd>,
    phone_end: Arc<LineEnd>,
}

impl Desktop {
    fn with_line(fails: bool, arrives_during_send: Option<Vec<u8>>) -> Self {
        let static_key_pair = X25519KeyPair::generate(&SystemRandom).unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let enrolled = Arc::new(Mutex::new(Vec::new()));
        let clock = FakeClock::at(START);
        let (kept_events, kept_devices) = (Arc::clone(&events), Arc::clone(&enrolled));
        let static_public_key = static_key_pair.public_key;
        let service = PairingService::new(PairingParts {
            static_key_pair,
            enroll: Box::new(move |device| kept_devices.lock().unwrap().push(device)),
            on_event: Box::new(move |event| kept_events.lock().unwrap().push(event)),
            reports: Arc::new(KeptReports::default()),
            random: Arc::new(SystemRandom),
            clock: Arc::clone(&clock) as Arc<dyn Clock>,
            runtime: Handle::current(),
        });
        let (near, far) = (Arc::<Listeners>::default(), Arc::<Listeners>::default());
        let end = |here: &Arc<Listeners>, there: &Arc<Listeners>, fails, arriving| {
            Arc::new(LineEnd {
                here: Arc::clone(here),
                there: Arc::clone(there),
                fails,
                arrives_during_send: Mutex::new(arriving),
            })
        };
        Self {
            service: Arc::new(service),
            static_public_key,
            events,
            enrolled,
            clock,
            here: end(&near, &far, fails, arrives_during_send),
            phone_end: end(&far, &near, false, None),
        }
    }

    fn new() -> Self {
        Self::with_line(false, None)
    }

    /// Mints the token and waits for the phone.
    fn start(&self) -> PairingToken {
        let token = self.service.mint_token().unwrap();
        self.service
            .start(Arc::clone(&self.here) as Arc<dyn Transport>)
            .unwrap();
        token
    }

    fn hears(&self, frame: &[u8]) {
        self.phone_end.send(frame).unwrap();
    }

    fn take_events(&self) -> Vec<PairingEvent> {
        std::mem::take(&mut self.events.lock().unwrap())
    }

    fn failure(&self) -> String {
        match self.take_events().as_slice() {
            [PairingEvent::Failed { reason }] => reason.clone(),
            other => format!("not one failure: {other:?}"),
        }
    }
}

/// A phone that scanned the QR code.
struct Phone {
    key: X25519KeyPair,
    handshake: Arc<Mutex<Handshake>>,
    confirm_cipher: Arc<Mutex<Option<CipherState>>>,
}

impl Phone {
    fn with_token(desktop: &Desktop, token: &[u8; 32]) -> Self {
        let key = X25519KeyPair::generate(&SystemRandom).unwrap();
        let options = PairingInitiatorOptions {
            local_static: &key,
            remote_static: &desktop.static_public_key,
            pairing_token: token,
            protocol_version: PROTOCOL_VERSION,
        };
        let handshake =
            create_pairing_initiator_handshake(&options, Arc::new(SystemRandom)).unwrap();
        let handshake = Arc::new(Mutex::new(handshake));
        let confirm_cipher = Arc::new(Mutex::new(None));
        let (reading, cipher) = (Arc::clone(&handshake), Arc::clone(&confirm_cipher));
        let _stays_subscribed = desktop.phone_end.on_frame(Box::new(move |frame| {
            let mut handshake = reading.lock().unwrap();
            handshake.read_message(frame).unwrap();
            let finished = handshake.take_finished();
            *cipher.lock().unwrap() = finished.map(|finished| finished.initiator_to_responder);
        }));
        Self {
            key,
            handshake,
            confirm_cipher,
        }
    }

    fn first_message(&self, name: &str) -> Vec<u8> {
        self.handshake
            .lock()
            .unwrap()
            .write_message(name.as_bytes())
            .unwrap()
    }

    fn confirm(&self) -> Vec<u8> {
        let mut cipher = self.confirm_cipher.lock().unwrap();
        seal_pairing_confirm(cipher.as_mut().unwrap()).unwrap()
    }

    fn device_id(&self) -> String {
        bytes_to_hex(&self.key.public_key)
    }

    /// What both screens show.
    fn sas_event(&self) -> PairingEvent {
        let hash = self.handshake.lock().unwrap().handshake_hash();
        PairingEvent::Sas {
            sas: derive_short_authentication_string(&hash),
            phone_static_public_key_hex: self.device_id(),
        }
    }
}

fn pair_as(name: &str) -> (Desktop, Phone, PairingEvent) {
    let desktop = Desktop::new();
    let token = desktop.start();
    let phone = Phone::with_token(&desktop, &token.token);
    desktop.hears(&phone.first_message(name));
    assert_eq!(desktop.take_events(), [phone.sas_event()]);
    desktop.hears(&phone.confirm());
    let confirmed = desktop.take_events().remove(0);
    (desktop, phone, confirmed)
}

#[tokio::test]
async fn pairs_and_grants_everything() {
    let (desktop, phone, confirmed) = pair_as("Test Phone");
    let device_id = phone.device_id();
    let expected = PairingEvent::Confirmed {
        device_id: device_id.clone(),
        display_name: "Test Phone".to_owned(),
    };
    assert_eq!(confirmed, expected);
    let device = EnrolledDevice {
        device_id,
        static_public_key: phone.key.public_key,
        display_name: "Test Phone".to_owned(),
        capabilities: CapabilityVerb::ALL.to_vec(),
        access_level: MobileAccessLevel::Full,
        expires_at: None,
    };
    assert_eq!(*desktop.enrolled.lock().unwrap(), [device]);
    assert_eq!(DEFAULT_PAIRING_CAPABILITIES, CapabilityVerb::ALL);

    // It is over: it listens no longer, and neither a second yes nor a cancel counts.
    assert_eq!(desktop.here.here.count(), 0);
    desktop.hears(&phone.confirm());
    desktop.service.cancel(None);
    assert_eq!(desktop.take_events(), []);
    assert_eq!(desktop.enrolled.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn cleans_the_name_the_phone_gives() {
    let long_name = "a".repeat(100);
    for (given, shown) in [
        ("  My\u{7}Phone  ", "MyPhone"),
        (long_name.as_str(), &long_name[..64]),
        ("   ", "Paired Device"),
    ] {
        let (_, phone, confirmed) = pair_as(given);
        let expected = PairingEvent::Confirmed {
            device_id: phone.device_id(),
            display_name: shown.to_owned(),
        };
        assert_eq!(confirmed, expected);
    }
}

#[test]
fn cleans_a_name_as_the_original_does() {
    for case in cases("sanitize-device-name") {
        case.assert_returns(&sanitize_device_name(&case.argument::<String>(0)));
    }
}

#[tokio::test]
async fn a_frame_that_does_not_prove_the_token_costs_the_phone_nothing() {
    let desktop = Desktop::new();
    let token = desktop.start();
    desktop.hears(&[1, 2, 3, 4]);
    desktop.hears(&[]);
    let stranger = Desktop::new();
    let attacker = Phone::with_token(&stranger, &[7; 32]);
    desktop.hears(&attacker.first_message("Attacker"));
    let wrong_token = Phone::with_token(&desktop, &[7; 32]);
    desktop.hears(&wrong_token.first_message("Attacker"));
    assert_eq!(desktop.take_events(), []);

    // The line reaches every listener, so the real phone gets one of its own.
    desktop.phone_end.here.all.lock().unwrap().clear();
    let phone = Phone::with_token(&desktop, &token.token);
    desktop.hears(&phone.first_message("Real Phone"));
    desktop.hears(&phone.confirm());
    let confirmed = PairingEvent::Confirmed {
        device_id: phone.device_id(),
        display_name: "Real Phone".to_owned(),
    };
    assert_eq!(desktop.take_events(), [phone.sas_event(), confirmed]);
}

#[tokio::test]
async fn a_second_phone_that_scans_the_same_code_gets_nowhere() {
    let desktop = Desktop::new();
    let token = desktop.start();
    let first = Phone::with_token(&desktop, &token.token);
    desktop.hears(&first.first_message("First Phone"));
    assert_eq!(desktop.take_events(), [first.sas_event()]);

    // The line reaches every listener, so the second phone gets one of its own.
    desktop.phone_end.here.all.lock().unwrap().clear();
    let second = Phone::with_token(&desktop, &token.token);
    desktop.hears(&second.first_message("Second Phone"));
    assert_eq!(desktop.take_events(), []);
    assert!(second.confirm_cipher.lock().unwrap().is_none());

    desktop.hears(&first.confirm());
    let confirmed = PairingEvent::Confirmed {
        device_id: first.device_id(),
        display_name: "First Phone".to_owned(),
    };
    assert_eq!(desktop.take_events(), [confirmed]);
    assert_eq!(desktop.enrolled.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn ignores_a_yes_that_does_not_open() {
    let desktop = Desktop::new();
    let token = desktop.start();
    let phone = Phone::with_token(&desktop, &token.token);
    desktop.hears(&phone.first_message("Test Phone"));
    desktop.take_events();
    desktop.hears(&[1, 2, 3, 4]);
    desktop.hears(&[5, 6, 7, 8]);
    assert_eq!(desktop.take_events(), []);
    assert!(desktop.enrolled.lock().unwrap().is_empty());
    desktop.hears(&phone.confirm());
    assert_eq!(desktop.enrolled.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn fails_at_once_when_the_answer_cannot_be_sent() {
    let desktop = Desktop::with_line(true, None);
    let token = desktop.start();
    let phone = Phone::with_token(&desktop, &token.token);
    desktop.hears(&phone.first_message("Test Phone"));
    assert_eq!(
        desktop.failure(),
        "Pairing handshake failed while sending the response"
    );
}

#[tokio::test]
async fn a_frame_that_arrives_inside_send_does_not_end_the_pairing() {
    let desktop = Desktop::with_line(false, Some(vec![9; 4]));
    let token = desktop.start();
    let phone = Phone::with_token(&desktop, &token.token);
    desktop.hears(&phone.first_message("Test Phone"));
    assert_eq!(desktop.take_events(), [phone.sas_event()]);
    desktop.hears(&phone.confirm());
    assert_eq!(desktop.enrolled.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn starts_once_and_only_with_a_token() {
    let desktop = Desktop::new();
    let line = || Arc::clone(&desktop.here) as Arc<dyn Transport>;
    let error = desktop.service.start(line()).unwrap_err();
    assert_eq!(
        error.to_string(),
        "mintToken() must be called before start()"
    );
    desktop.start();
    let error = desktop.service.mint_token().unwrap_err();
    assert_eq!(
        error.to_string(),
        "mintToken() already called for this ceremony"
    );
    let error = desktop.service.start(line()).unwrap_err();
    assert_eq!(
        error.to_string(),
        "Cannot start a pairing ceremony while phase is \"waiting-for-phone\""
    );
}

#[tokio::test]
async fn tells_of_a_cancel_once() {
    let desktop = Desktop::new();
    desktop.start();
    desktop.service.cancel(Some("User backed out"));
    desktop.service.cancel(None);
    let reason = "User backed out".to_owned();
    assert_eq!(desktop.take_events(), [PairingEvent::Cancelled { reason }]);

    let other = Desktop::new();
    other.service.cancel(None);
    let reason = "Cancelled by user".to_owned();
    assert_eq!(other.take_events(), [PairingEvent::Cancelled { reason }]);
}

#[tokio::test]
async fn refuses_a_token_that_is_too_old_and_takes_one_that_is_almost() {
    for (age, is_taken) in [
        (PAIRING_TOKEN_TTL_MS - 1, true),
        (PAIRING_TOKEN_TTL_MS, false),
    ] {
        let desktop = Desktop::new();
        let token = desktop.start();
        desktop.clock.wait(age);
        let phone = Phone::with_token(&desktop, &token.token);
        desktop.hears(&phone.first_message("Test Phone"));
        if is_taken {
            assert_eq!(desktop.take_events(), [phone.sas_event()]);
        } else {
            assert_eq!(desktop.failure(), "Pairing token expired or already used");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn gives_up_on_a_phone_that_does_not_come() {
    let desktop = Desktop::new();
    desktop.start();
    wait(PAIRING_TOKEN_TTL_MS - 1, PAIRING_TOKEN_TTL_MS).await;
    assert_eq!(desktop.take_events(), []);
    wait(1, 1).await;
    assert_eq!(
        desktop.failure(),
        "Timed out waiting for your phone. Pair again."
    );
}

#[tokio::test(start_paused = true)]
async fn gives_up_on_a_phone_that_never_says_yes() {
    let desktop = Desktop::new();
    let token = desktop.start();
    let phone = Phone::with_token(&desktop, &token.token);
    desktop.hears(&phone.first_message("Test Phone"));
    desktop.take_events();
    wait(SAS_PENDING_TIMEOUT_MS - 1, SAS_PENDING_TIMEOUT_MS).await;
    assert_eq!(desktop.take_events(), []);
    wait(1, 1).await;
    assert_eq!(
        desktop.failure(),
        "Timed out waiting for your phone. Pair again."
    );
}

/// The phone's yes may come inside `send`, before the desktop has shown the code.
#[tokio::test]
async fn a_yes_that_comes_inside_send_still_enrolls() {
    let desktop = Desktop::new();
    let token = desktop.start();
    let phone = Phone::with_token(&desktop, &token.token);
    let first = phone.first_message("Fast Phone");
    let has_answered = AtomicBool::new(false);
    let (cipher, desktop_hears) = (
        Arc::clone(&phone.confirm_cipher),
        Arc::clone(&desktop.phone_end.there),
    );
    let _stays_subscribed = desktop.phone_end.on_frame(Box::new(move |_| {
        if !has_answered.swap(true, Ordering::SeqCst) {
            let yes = seal_pairing_confirm(cipher.lock().unwrap().as_mut().unwrap()).unwrap();
            desktop_hears.hear(&yes);
        }
    }));
    desktop.hears(&first);
    assert_eq!(desktop.enrolled.lock().unwrap().len(), 1);
    let confirmed = PairingEvent::Confirmed {
        device_id: phone.device_id(),
        display_name: "Fast Phone".to_owned(),
    };
    assert_eq!(desktop.take_events(), [confirmed, phone.sas_event()]);
}

/// A cancel can come from another thread while the answer goes out, which the original cannot see.
#[tokio::test]
async fn no_code_comes_up_after_a_cancel() {
    let desktop = Desktop::new();
    let token = desktop.start();
    let phone = Phone::with_token(&desktop, &token.token);
    let first = phone.first_message("Test Phone");
    let service = Arc::clone(&desktop.service);
    let _stays_subscribed = desktop
        .phone_end
        .on_frame(Box::new(move |_| service.cancel(None)));
    desktop.hears(&first);
    let reason = "Cancelled by user".to_owned();
    assert_eq!(desktop.take_events(), [PairingEvent::Cancelled { reason }]);
}

#[test]
fn a_token_holds_for_ten_minutes_and_once() {
    let now = 1_000_000;
    let mut token = PairingToken::mint(&SystemRandom, now).unwrap();
    assert_eq!(token.expires_at - token.created_at, 10 * 60 * 1000);
    assert!(token.is_valid(now));
    assert!(token.is_valid(token.expires_at - 1));
    assert!(!token.is_valid(token.expires_at));
    assert!(!token.is_valid(token.expires_at + 1));
    token.consumed = true;
    assert!(!token.is_valid(now));
    assert!(!format!("{token:?}").contains("token:"));
}

/// A line on which the user cancels while the desktop begins to listen, and a frame still comes in.
struct CancelledAsItSubscribes {
    line: Arc<LineEnd>,
    service: Arc<PairingService>,
}

impl Transport for CancelledAsItSubscribes {
    fn state(&self) -> TransportState {
        self.line.state()
    }

    fn connect(&self) -> Connecting<'_> {
        self.line.connect()
    }

    fn send(&self, frame: &[u8]) -> Result<(), TransportError> {
        self.line.send(frame)
    }

    fn close(&self) {}

    fn on_frame(&self, listener: FrameListener) -> Unsubscribe {
        let unsubscribe = self.line.on_frame(listener);
        self.service.cancel(None);
        self.line.here.hear(&[1, 2, 3]);
        unsubscribe
    }

    fn on_state_change(&self, listener: StateListener) -> Unsubscribe {
        self.line.on_state_change(listener)
    }
}

#[tokio::test]
async fn a_pairing_cancelled_as_it_begins_stops_listening() {
    let desktop = Desktop::new();
    desktop.service.mint_token().unwrap();
    let line = CancelledAsItSubscribes {
        line: Arc::clone(&desktop.here),
        service: Arc::clone(&desktop.service),
    };
    desktop.service.start(Arc::new(line)).unwrap();
    assert_eq!(desktop.here.here.count(), 0);
    let reason = "Cancelled by user".to_owned();
    assert_eq!(desktop.take_events(), [PairingEvent::Cancelled { reason }]);
}

/// Random bytes for the token, and none after that.
struct GivesOnce(AtomicBool);

impl RandomSource for GivesOnce {
    fn fill(&self, bytes: &mut [u8]) -> Result<(), RandomError> {
        if self.0.swap(true, Ordering::SeqCst) {
            return Err(RandomError("none left".to_owned()));
        }
        SystemRandom.fill(bytes)
    }
}

/// From `pairing-service.ts`: an answer that cannot be made ends the pairing with its reason, and is reported.
#[tokio::test]
async fn says_so_when_the_answer_cannot_be_made() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let reports = Arc::new(KeptReports::default());
    let static_key_pair = X25519KeyPair::generate(&SystemRandom).unwrap();
    let static_public_key = static_key_pair.public_key;
    let kept_events = Arc::clone(&events);
    let service = PairingService::new(PairingParts {
        static_key_pair,
        enroll: Box::new(|_| panic!("nothing is enrolled")),
        on_event: Box::new(move |event| kept_events.lock().unwrap().push(event)),
        reports: Arc::clone(&reports) as _,
        random: Arc::new(GivesOnce(AtomicBool::new(false))),
        clock: FakeClock::at(START) as Arc<dyn Clock>,
        runtime: Handle::current(),
    });
    let token = service.mint_token().unwrap();
    let here = Arc::<Listeners>::default();
    let line = Arc::new(LineEnd {
        here: Arc::clone(&here),
        there: Arc::default(),
        fails: false,
        arrives_during_send: Mutex::new(None),
    });
    service.start(line as Arc<dyn Transport>).unwrap();

    let key = X25519KeyPair::generate(&SystemRandom).unwrap();
    let options = PairingInitiatorOptions {
        local_static: &key,
        remote_static: &static_public_key,
        pairing_token: &token.token,
        protocol_version: PROTOCOL_VERSION,
    };
    let mut phone = create_pairing_initiator_handshake(&options, Arc::new(SystemRandom)).unwrap();
    here.hear(&phone.write_message(b"Test Phone").unwrap());

    let reason = "Pairing handshake failed to construct the response".to_owned();
    assert_eq!(*events.lock().unwrap(), [PairingEvent::Failed { reason }]);
    let reports = reports.all();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0]["tags"]["stage"], "pairing_write");
}
