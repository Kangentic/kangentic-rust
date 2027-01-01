//! What a phone's session does when the connection or the computer under it gives way.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use kangentic_protocol::capabilities::verbs::CapabilitySet;
use kangentic_protocol::crypto::random::{RandomError, RandomSource, SystemRandom};
use kangentic_protocol::transport::{
    Connecting, FrameListener, StateListener, Transport, TransportError, TransportState,
    Unsubscribe,
};

use crate::session::bridge_session::{
    BridgeSession, BridgeSessionParts, SessionEvent, SessionTransport,
};
use crate::testing::{KeptReports, ManualClock, TestBackground, identity};

/// A connection that is open, and counts what is done to it.
#[derive(Default)]
struct Line {
    /// The next send finds the connection gone, and nobody is told.
    drops_on_send: AtomicBool,
    dropped: AtomicBool,
    sent: AtomicUsize,
    listening: Mutex<Vec<Arc<FrameListener>>>,
}

impl Transport for Line {
    fn state(&self) -> TransportState {
        if self.dropped.load(Ordering::SeqCst) {
            TransportState::Reconnecting
        } else {
            TransportState::Connected
        }
    }

    fn connect(&self) -> Connecting<'_> {
        Box::pin(async { Ok(()) })
    }

    fn send(&self, _: &[u8]) -> Result<(), TransportError> {
        self.sent.fetch_add(1, Ordering::SeqCst);
        if self.drops_on_send.load(Ordering::SeqCst) {
            self.dropped.store(true, Ordering::SeqCst);
        }
        Ok(())
    }

    fn close(&self) {}

    fn on_frame(&self, listener: FrameListener) -> Unsubscribe {
        self.listening.lock().unwrap().push(Arc::new(listener));
        Box::new(|| {})
    }

    fn on_state_change(&self, _: StateListener) -> Unsubscribe {
        Box::new(|| {})
    }
}

impl SessionTransport for Line {
    fn current_dial_id(&self) -> Option<String> {
        None
    }
    fn relay_ping_age_ms(&self) -> Option<i64> {
        None
    }
    fn buffered_amount(&self) -> usize {
        0
    }
    fn redial(&self, _: &str) {}
}

struct NoBytes;

impl RandomSource for NoBytes {
    fn fill(&self, _: &mut [u8]) -> Result<(), RandomError> {
        Err(RandomError("none left".to_owned()))
    }
}

struct Phone {
    session: Rc<BridgeSession>,
    background: Rc<TestBackground>,
    heard: Rc<RefCell<Vec<SessionEvent>>>,
}

fn phone(line: &Arc<Line>, random: Arc<dyn RandomSource>) -> Phone {
    let heard = Rc::<RefCell<Vec<SessionEvent>>>::default();
    let kept = Rc::clone(&heard);
    let background = Rc::new(TestBackground::default());
    let session = BridgeSession::new(BridgeSessionParts {
        device_id: "phone-1".to_owned(),
        static_key_pair: identity().static_key_pair,
        remote_static_public_key: [3; 32],
        capabilities: CapabilitySet::default(),
        transport: Arc::clone(line) as Arc<dyn SessionTransport>,
        on_event: Rc::new(move |_, event| kept.borrow_mut().push(event)),
        timers: ManualClock::with_timers().1,
        background: background.clone(),
        random,
        reports: Arc::new(KeptReports::default()),
    });
    Phone {
        session,
        background,
        heard,
    }
}

#[test]
fn a_session_that_is_started_twice_hears_each_frame_once() {
    let line = Arc::new(Line::default());
    let phone = phone(&line, Arc::new(SystemRandom));
    phone.session.start();
    phone.session.start();
    assert_eq!(line.listening.lock().unwrap().len(), 1);
    assert_eq!(line.sent.load(Ordering::SeqCst), 1, "one handshake");
}

#[test]
fn a_frame_that_was_on_its_way_when_the_session_ended_is_dropped() {
    let line = Arc::new(Line::default());
    let phone = phone(&line, Arc::new(SystemRandom));
    phone.session.start();
    phone.background.run();
    let arrives = Arc::clone(&line.listening.lock().unwrap()[0]);
    arrives(&[255, 1, 2, 3]);
    phone.session.dispose();
    phone.background.run();
    let heard = phone.heard.borrow();
    assert!(
        !heard
            .iter()
            .any(|event| matches!(event, SessionEvent::FrameRejected(_))),
        "nobody reads it any more"
    );
}

#[test]
fn a_frame_for_a_session_that_was_let_go_reaches_nobody() {
    let line = Arc::new(Line::default());
    let phone = phone(&line, Arc::new(SystemRandom));
    phone.session.start();
    phone.background.run();
    let arrives = Arc::clone(&line.listening.lock().unwrap()[0]);
    drop(phone.session);
    let before = phone.heard.borrow().len();
    arrives(&[255, 1, 2, 3]);
    phone.background.run();
    assert_eq!(phone.heard.borrow().len(), before);
}

/// The session reads what arrived until it agrees with the connection. When nothing arrived, it goes on.
#[test]
fn a_connection_that_ends_without_a_word_does_not_hold_the_session_up() {
    let line = Arc::new(Line::default());
    line.drops_on_send.store(true, Ordering::SeqCst);
    let phone = phone(&line, Arc::new(SystemRandom));
    phone.session.start();
    assert_eq!(line.sent.load(Ordering::SeqCst), 1);
}

/// A handshake without fresh random bytes would have keys that somebody can guess, so none goes out.
#[test]
fn a_computer_with_no_random_bytes_sends_no_handshake() {
    let line = Arc::new(Line::default());
    let phone = phone(&line, Arc::new(NoBytes));
    phone.session.start();
    assert_eq!(line.sent.load(Ordering::SeqCst), 0);
}
