//! What a pairing does with what reaches it after its end, and how an upload folder is named.

use crate::common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use common::KeptReports;
use kangentic_analytics::outside::SystemClock;
use kangentic_mobile_bridge_relay::pairing::service::{PairingParts, PairingService};
use kangentic_mobile_bridge_relay::uploads::names::upload_folder_name;
use kangentic_protocol::crypto::handshake::{
    PairingInitiatorOptions, create_pairing_initiator_handshake,
};
use kangentic_protocol::crypto::primitives::X25519KeyPair;
use kangentic_protocol::crypto::random::SystemRandom;
use kangentic_protocol::transport::{
    Connecting, FrameListener, StateListener, Transport, TransportError, TransportState,
    Unsubscribe,
};
use kangentic_protocol::version::PROTOCOL_VERSION;
use tokio::runtime::Handle;

#[derive(Default)]
struct Line {
    listeners: Mutex<Vec<Arc<FrameListener>>>,
}

impl Transport for Line {
    fn state(&self) -> TransportState {
        TransportState::Connected
    }

    fn connect(&self) -> Connecting<'_> {
        Box::pin(async { Ok(()) })
    }

    fn send(&self, _: &[u8]) -> Result<(), TransportError> {
        Ok(())
    }

    fn close(&self) {}

    fn on_frame(&self, listener: FrameListener) -> Unsubscribe {
        self.listeners.lock().unwrap().push(Arc::new(listener));
        Box::new(|| {})
    }

    fn on_state_change(&self, _: StateListener) -> Unsubscribe {
        Box::new(|| {})
    }
}

/// A pairing with a minted token, and the first message of a phone that scanned its code.
fn service(events: &Arc<AtomicUsize>) -> (Arc<PairingService>, Vec<u8>) {
    let kept = Arc::clone(events);
    let static_key_pair = X25519KeyPair::generate(&SystemRandom).unwrap();
    let static_public_key = static_key_pair.public_key;
    let service = Arc::new(PairingService::new(PairingParts {
        static_key_pair,
        enroll: Box::new(|_| {}),
        on_event: Box::new(move |_| {
            kept.fetch_add(1, Ordering::SeqCst);
        }),
        reports: Arc::new(KeptReports::default()),
        random: Arc::new(SystemRandom),
        clock: Arc::new(SystemClock),
        runtime: Handle::current(),
    }));
    let token = service.mint_token().unwrap();
    let phone_key = X25519KeyPair::generate(&SystemRandom).unwrap();
    let options = PairingInitiatorOptions {
        local_static: &phone_key,
        remote_static: &static_public_key,
        pairing_token: &token.token,
        protocol_version: PROTOCOL_VERSION,
    };
    let mut phone = create_pairing_initiator_handshake(&options, Arc::new(SystemRandom)).unwrap();
    let first_message = phone.write_message(b"Phone").unwrap();
    (service, first_message)
}

#[tokio::test(start_paused = true)]
async fn a_frame_that_was_on_its_way_after_a_cancel_says_nothing() {
    let line = Arc::new(Line::default());
    let events = Arc::default();
    let (service, first_message) = service(&events);
    service
        .start(Arc::clone(&line) as Arc<dyn Transport>)
        .unwrap();
    service.cancel(None);
    let after_cancel = events.load(Ordering::SeqCst);
    let arrives = Arc::clone(&line.listeners.lock().unwrap()[0]);
    // Without the cancel, this message would show the numbers to compare.
    arrives(&first_message);
    assert_eq!(events.load(Ordering::SeqCst), after_cancel);
}

/// A computer whose clock is before 1970 still names a folder, as the original does.
#[test]
fn an_upload_begun_before_1970_has_a_folder_with_a_minus() {
    assert_eq!(upload_folder_name(-36, "id"), "-10-id");
}
