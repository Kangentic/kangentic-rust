//! What a phone asks for and gets, through the steps of `fixtures/record/phone.ts`.

use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use futures_util::FutureExt;
use kangentic_activity_tracking::Timers;
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_analytics_push::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_analytics_push::mobile_bridge::push::registration_store::PushRegistrationStore;
use kangentic_mobile_protocol::capabilities::verbs::{CapabilitySet, CapabilityVerb};
use kangentic_mobile_protocol::crypto::handshake::{SessionHandshakeOptions, create_session_handshake};
use kangentic_mobile_protocol::crypto::primitives::X25519KeyPair;
use kangentic_mobile_protocol::crypto::random::SystemRandom;
use kangentic_mobile_protocol::crypto::secretstream::{SecretstreamPair, derive_secretstream_pair};
use kangentic_mobile_protocol::events::event::BoardChange;
use kangentic_mobile_protocol::transport::{
    Connecting, FrameListener, StateListener, Transport, TransportError, TransportState, Unsubscribe,
};
use kangentic_mobile_protocol::version::PROTOCOL_VERSION;
use kangentic_mobile_protocol::wire::framing::decode_message;
use kangentic_mobile_protocol::wire::session_frame::{
    SessionFrameKind, unwrap_session_frame, wrap_session_frame,
};
use kangentic_pty_sessions::events::{Events, ManagerEvent};
use kangentic_shared_types::Session;
use kangentic_transitions::spawn_progress::SpawnProgress;
use kangentic_workflow_core::agent_app::Background;
use serde_json::{Value, json};

use super::world::World;
use crate::app::{ChecksFailure, PhoneApp, PhoneBoards};
use crate::board_event_bus::{BoardChanged, BoardEventBus};
use crate::capability_router::{CapabilityRequest, CapabilityRouter};
use crate::handlers::pull_request_checks::SharedChecks;
use crate::handlers::read_board::{BoardFeeds, read_board, start_blocked_reasons_of};
use crate::handlers::read_diff::read_diff;
use crate::queue_place_feed::QueuePlaceFeed;
use crate::session::bridge_session::{BridgeSession, BridgeSessionParts, SessionTransport};
use crate::session::subscription_registry::SubscriptionRegistry;
use crate::spawn_progress_feed::SpawnProgressFeed;
use crate::testing::{Log, ManualClock, MemoryDisk, PlainFacts, TestBackground, cases};

/// The router's own reports.
struct VerbReports(Arc<Log>);

impl ErrorReports for VerbReports {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        let tags = json!({ "verb": details.tags["verb"] });
        self.0.note(json!({ "fails": error.error().name, "tags": tags }));
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

struct Ends {
    state: TransportState,
    handshake: Vec<u8>,
    streams: Option<SecretstreamPair>,
}

/// A phone at the other end of the relay, which notes each event it hears.
struct Phone {
    keys: X25519KeyPair,
    desktop_public_key: [u8; 32],
    ends: Mutex<Ends>,
    frames: Mutex<Option<Arc<FrameListener>>>,
    states: Mutex<Option<Arc<StateListener>>>,
    log: Arc<Log>,
}

impl Phone {
    /// A session of `phone-1`, with the handshake done.
    fn connect(
        log: &Arc<Log>,
        granted: &[String],
        background: &Rc<TestBackground>,
    ) -> (Arc<Self>, Rc<BridgeSession>) {
        let desktop = X25519KeyPair::generate(&SystemRandom).unwrap();
        let phone = Arc::new(Self {
            keys: X25519KeyPair::generate(&SystemRandom).unwrap(),
            desktop_public_key: desktop.public_key,
            ends: Mutex::new(Ends {
                state: TransportState::Connected,
                handshake: Vec::new(),
                streams: None,
            }),
            frames: Mutex::default(),
            states: Mutex::default(),
            log: Arc::clone(log),
        });
        // Its own clock stands still, so no heartbeat is sent.
        let (_, timers) = ManualClock::with_timers();
        let session = BridgeSession::new(BridgeSessionParts {
            device_id: "phone-1".to_owned(),
            static_key_pair: desktop,
            remote_static_public_key: phone.keys.public_key,
            capabilities: CapabilitySet::from_names(granted),
            transport: phone.clone(),
            on_event: Rc::new(|_, _| {}),
            timers,
            background: background.clone(),
            random: Arc::new(SystemRandom),
            reports: log.clone(),
        });
        session.start();
        phone.answer();
        background.run();
        assert!(session.is_established());
        (phone, session)
    }

    fn answer(&self) {
        let options = SessionHandshakeOptions {
            initiator: false,
            local_static: &self.keys,
            remote_static: &self.desktop_public_key,
            protocol_version: PROTOCOL_VERSION,
        };
        let mut handshake = create_session_handshake(&options, Arc::new(SystemRandom)).unwrap();
        let message = {
            let mut ends = self.ends.lock().unwrap();
            handshake.read_message(&ends.handshake).unwrap();
            let message = handshake.write_message(&[]).unwrap();
            let chaining_key = handshake.take_finished().unwrap().chaining_key;
            ends.streams = Some(derive_secretstream_pair(&chaining_key, false));
            message
        };
        let listener = self.frames.lock().unwrap().clone().unwrap();
        listener(&wrap_session_frame(SessionFrameKind::Handshake, &message));
    }

    fn link(&self, is_up: bool, background: &TestBackground) {
        let state = if is_up {
            TransportState::Connected
        } else {
            TransportState::Reconnecting
        };
        self.ends.lock().unwrap().state = state;
        let listener = self.states.lock().unwrap().clone().unwrap();
        listener(state);
        if is_up {
            background.run();
            self.answer();
        }
    }
}

impl Transport for Phone {
    fn state(&self) -> TransportState {
        self.ends.lock().unwrap().state
    }

    fn connect(&self) -> Connecting<'_> {
        Box::pin(async { Ok(()) })
    }

    fn send(&self, frame: &[u8]) -> Result<(), TransportError> {
        let mut ends = self.ends.lock().unwrap();
        match unwrap_session_frame(frame).unwrap() {
            (SessionFrameKind::Handshake, payload) => ends.handshake = payload.to_vec(),
            (SessionFrameKind::Application, payload) => {
                let (_, plaintext) = ends.streams.as_mut().unwrap().receive.open(payload).unwrap();
                let message = decode_message(&plaintext).unwrap();
                self.log.note(json!({ "tells": message }));
            }
        }
        Ok(())
    }

    fn close(&self) {}

    fn on_frame(&self, listener: FrameListener) -> Unsubscribe {
        *self.frames.lock().unwrap() = Some(Arc::new(listener));
        Box::new(|| {})
    }

    fn on_state_change(&self, listener: StateListener) -> Unsubscribe {
        *self.states.lock().unwrap() = Some(Arc::new(listener));
        Box::new(|| {})
    }
}

impl SessionTransport for Phone {
    fn current_dial_id(&self) -> Option<String> {
        None
    }

    fn relay_ping_age_ms(&self) -> Option<i64> {
        None
    }

    fn buffered_amount(&self) -> usize {
        0
    }

    fn redial(&self, _reason: &str) {}
}

struct Stage {
    log: Arc<Log>,
    clock: Rc<ManualClock>,
    timers: Rc<Timers>,
    background: Rc<TestBackground>,
    world: Rc<World>,
    events: Events,
    board_events: Rc<BoardEventBus>,
    phone: Arc<Phone>,
    session: Rc<BridgeSession>,
    router: Rc<CapabilityRouter>,
    subscriptions: Rc<SubscriptionRegistry>,
    requests: usize,
}

/// The handlers as the service puts them in.
fn register(
    router: &CapabilityRouter,
    app: &PhoneApp,
    feeds: (Rc<SpawnProgressFeed>, Rc<QueuePlaceFeed>),
    registrations: PushRegistrationStore,
    subscriptions: &Rc<SubscriptionRegistry>,
) {
    let checks = Rc::new(SharedChecks::default());
    let (board_app, own) = (app.clone(), Rc::clone(subscriptions));
    router.register(
        CapabilityVerb::ReadBoard,
        Rc::new(move |request, session| {
            let feeds = BoardFeeds {
                spawn_progress: &feeds.0,
                queue_places: &feeds.1,
            };
            let answer = read_board(
                &board_app,
                feeds,
                &registrations,
                &own,
                &session,
                &request.payload,
            );
            async { answer }.boxed_local()
        }),
    );
    let (diff_app, own, diff_checks) = (app.clone(), Rc::clone(subscriptions), Rc::clone(&checks));
    router.register(
        CapabilityVerb::ReadDiff,
        Rc::new(move |request, session| {
            let (app, checks, own) = (diff_app.clone(), Rc::clone(&diff_checks), Rc::clone(&own));
            async move { read_diff(&app, &checks, &own, &session, &request.payload).await }.boxed_local()
        }),
    );
    let send_app = app.clone();
    router.register(
        CapabilityVerb::SendUserMessage,
        Rc::new(move |request, _| {
            let (app, checks) = (send_app.clone(), Rc::clone(&checks));
            async move {
                let id = |key: &str| request.payload[key].as_str().unwrap();
                checks.answer_send(&app, id("projectId"), id("taskId")).await
            }
            .boxed_local()
        }),
    );
}

impl Stage {
    fn new(facts: Value, granted: &[String], files: &BTreeMap<String, String>) -> Self {
        let log = Arc::new(Log::default());
        let (clock, timers) = ManualClock::with_timers();
        let words = SpawnProgress::new(Rc::clone(&timers), Rc::new(|_, _| {}));
        let world = World::new(facts, Arc::clone(&log), Rc::clone(&words));
        let board_events = Rc::new(BoardEventBus::new());
        let app = PhoneApp {
            boards: world.clone(),
            sessions: world.clone(),
            workflows: world.clone(),
            diffs: world.clone(),
            pull_requests: world.clone(),
            board_events: Rc::clone(&board_events),
            timers: Rc::clone(&timers),
            reports: world.clone(),
        };
        let spawn_feed = SpawnProgressFeed::new(
            Box::new(|_| Ok(Some("p1".to_owned()))),
            Rc::clone(&timers),
            log.clone(),
        );
        spawn_feed.start(&words);
        let line = Rc::clone(&world);
        let queue_feed = QueuePlaceFeed::new(
            Box::new(move || Ok(line.queue().unwrap())),
            Rc::clone(&timers),
            log.clone(),
        );
        let events = Events::default();
        queue_feed.start(&events);
        let disk = MemoryDisk::with(files);
        let registrations = PushRegistrationStore::new(Path::new("/config"), disk.clone(), disk, log.clone());
        let subscriptions = Rc::new(SubscriptionRegistry::default());
        let router = Rc::new(CapabilityRouter::new(
            Arc::new(VerbReports(Arc::clone(&log))),
            Rc::new(PlainFacts),
        ));
        register(
            &router,
            &app,
            (spawn_feed, queue_feed),
            registrations,
            &subscriptions,
        );
        let background = Rc::default();
        let (phone, session) = Phone::connect(&log, granted, &background);
        Self {
            log,
            clock,
            timers,
            background,
            world,
            events,
            board_events,
            phone,
            session,
            router,
            subscriptions,
            requests: 0,
        }
    }

    /// Lets everything that waits for nothing go on.
    fn settle(&self) {
        for _ in 0..10 {
            self.background.run();
        }
    }

    fn ask(&mut self, verb: &str, payload: &Value) {
        self.requests += 1;
        let request = CapabilityRequest {
            request_id: format!("r{}", self.requests),
            verb: CapabilityVerb::from_wire(verb).unwrap(),
            payload: payload.clone(),
        };
        let (router, session, log) = (
            Rc::clone(&self.router),
            Rc::clone(&self.session),
            Arc::clone(&self.log),
        );
        self.background.spawn(
            async move {
                let answer = router.dispatch(request, &session).await;
                log.note(json!({ "answers": answer }));
            }
            .boxed_local(),
        );
    }

    fn board_changes(&self, project_id: &str, change: &str, ids: Vec<String>) {
        self.board_events.emit(&BoardChanged {
            project_id: project_id.to_owned(),
            change: BoardChange::from_wire(change).unwrap(),
            ids,
        });
    }

    fn step(&mut self, what: &str, values: &[Value]) {
        let text = |at: usize| values[at].as_str().unwrap();
        match what {
            "asks" => self.ask(text(0), &values[1]),
            "now" => self.world.change(&values[0]),
            "wait" => {
                for _ in 0..values[0].as_u64().unwrap().div_ceil(100) {
                    self.log.pass(100);
                    self.clock.advance(&self.timers, 100);
                    self.settle();
                }
            }
            "gives" => self.world.answer(Ok(values[0].clone())),
            "fails" => self.world.answer(Err(match text(0) {
                "sign-in" => {
                    ChecksFailure::SignInRequired(format!("Connect {} in Backlog > Import Tasks.", text(1)))
                }
                "unavailable" | "transient" => ChecksFailure::HostFailed,
                _ => ChecksFailure::Other(Caught::named("TypeError", text(1))),
            })),
            "board" => {
                let ids = values[2].as_array().unwrap();
                let ids = ids.iter().map(|id| id.as_str().unwrap().to_owned());
                self.board_changes(text(0), text(1), ids.collect());
            }
            "board-large" => {
                let id = "x".repeat(usize::try_from(values[0].as_u64().unwrap()).unwrap());
                self.board_changes("p1", "task-updated", vec![id]);
            }
            "words" => self.world.words.callback(text(0))(text(1)),
            "queue-changed" => {
                self.events.emit(&ManagerEvent::QueueChanged);
            }
            "files-change" => self.world.files_change(text(0)),
            "link" => self.phone.link(values[0].as_bool().unwrap(), &self.background),
            "keys" => {
                let mut keys = self.subscriptions.keys();
                keys.sort();
                self.log.note(json!({ "keys": keys }));
            }
            "leaves" => self.subscriptions.dispose(),
            other => panic!("no step is called {other}"),
        }
        self.settle();
    }
}

fn run(fixture: &str) {
    for case in cases(fixture) {
        let mut stage = Stage::new(case.argument(0), &case.argument::<Vec<String>>(1), case.files());
        for step in case.argument::<Vec<Vec<Value>>>(2) {
            stage.step(step[0].as_str().unwrap(), &step[1..]);
        }
        stage.subscriptions.dispose();
        case.assert_returns(&stage.log.entries());
    }
}

#[test]
fn boards() {
    run("read-board");
}

#[test]
fn workflow_facts() {
    run("workflow-facts");
}

#[test]
fn diffs() {
    run("read-diff");
}

#[test]
fn pull_request_checks() {
    run("pull-request-checks");
}

#[test]
fn start_blocked_reasons() {
    for case in cases("start-blocked-reasons") {
        let sessions: Vec<Session> = case.argument(0);
        let live: Vec<String> = case.argument(1);
        let live = live.iter().map(String::as_str).collect();
        let reasons: BTreeMap<_, _> = start_blocked_reasons_of(&sessions, &live).into_iter().collect();
        let reasons: Vec<_> = reasons.into_iter().collect();
        case.assert_returns(&reasons);
    }
}
