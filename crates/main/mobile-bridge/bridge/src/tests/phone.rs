//! What a phone asks for and gets, through the steps of `fixtures/record/phone.ts`.

pub(super) mod sessions;

use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::FutureExt;
use jiff::Timestamp;
use kangentic_activity_tracking::Timers;
use kangentic_agent_commands::COMMANDS;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_mobile_bridge_relay::push::registration_store::{
    PushRegistrationStore, Registrations,
};
use kangentic_protocol::capabilities::verbs::{CapabilitySet, CapabilityVerb};
use kangentic_protocol::crypto::handshake::{SessionHandshakeOptions, create_session_handshake};
use kangentic_protocol::crypto::primitives::X25519KeyPair;
use kangentic_protocol::crypto::random::SystemRandom;
use kangentic_protocol::crypto::secretstream::{SecretstreamPair, derive_secretstream_pair};
use kangentic_protocol::events::event::BoardChange;
use kangentic_protocol::transport::{
    Connecting, FrameListener, StateListener, Transport, TransportError, TransportState,
    Unsubscribe,
};
use kangentic_protocol::version::PROTOCOL_VERSION;
use kangentic_protocol::wire::framing::decode_message;
use kangentic_protocol::wire::session_frame::{
    SessionFrameKind, unwrap_session_frame, wrap_session_frame,
};
use kangentic_pty_sessions::events::ManagerEvent;
use kangentic_shared_domain::js::length;
use kangentic_shared_types::Session;
use kangentic_transition_engine::spawn::spawn_progress::SpawnProgress;
use kangentic_workflows::agent::agent_app::Background;
use serde_json::{Value, json};
use tokio::runtime::{self, Handle, Runtime};
use tokio::time::sleep;

use super::acting;
use super::logged::LogLines;
use super::world::{World, manager_event};
use crate::app::{ChecksFailure, PhoneApp, PhoneBoards};
use crate::board_event_bus::{BoardChanged, BoardEventBus};
use crate::capability_router::{CapabilityRequest, CapabilityRouter};
use crate::handlers::board_tool_allowlist::{
    BoardToolAccess, MOBILE_EXCLUDED_BOARD_TOOLS, is_board_tool_allowed,
    is_known_mobile_board_tool, mobile_board_tool_access,
};
use crate::handlers::read_board::start_blocked_reasons_of;
use crate::handlers::register::{HandlerParts, register_capability_handlers};
use crate::phone_sessions::PhoneSessions;
use crate::phone_tasks::PhoneActions;
use crate::queue_place_feed::QueuePlaceFeed;
use crate::request_spans::RequestSpans;
use crate::session::bridge_session::{BridgeSession, BridgeSessionParts, SessionTransport};
use crate::session::subscription_registry::SubscriptionRegistry;
use crate::spawn_progress_feed::SpawnProgressFeed;
use crate::testing::{Log, ManualClock, MemoryDisk, PlainFacts, TestBackground, cases};
use crate::transcripts::Transcripts;

/// The router's own reports.
pub(super) struct VerbReports(pub(super) Arc<Log>);

impl ErrorReports for VerbReports {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        let tags = json!({ "verb": details.tags["verb"] });
        self.0
            .note(json!({ "fails": error.error().name, "tags": tags }));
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
                let (_, plaintext) = ends
                    .streams
                    .as_mut()
                    .unwrap()
                    .receive
                    .open(payload)
                    .unwrap();
                let message = decode_message(&plaintext).unwrap();
                let mut told = serde_json::to_value(message).unwrap();
                if plaintext.len() > 100_000 {
                    told = json!("something large");
                }
                self.log.note(json!({ "tells": told }));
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

/// The app of the script.
pub(super) fn app_of(
    world: &Rc<World>,
    disk: &Arc<MemoryDisk>,
    background: &Rc<TestBackground>,
    (clock, timers): (&Rc<ManualClock>, &Rc<Timers>),
    runtime: &Handle,
) -> PhoneApp {
    PhoneApp {
        boards: world.clone(),
        sessions: world.clone(),
        workflows: world.clone(),
        diffs: world.clone(),
        pull_requests: world.clone(),
        transcripts: Rc::new(Transcripts::new(world.worker(), world.worker())),
        actions: PhoneActions {
            tasks: world.clone(),
            messages: world.clone(),
            terminals: world.clone(),
            tools: world.clone(),
            uploads: acting::uploads(&world.log, disk, world.worker(), runtime.clone()),
        },
        board_events: Rc::new(BoardEventBus::new()),
        background: background.clone(),
        clock: clock.clone(),
        timers: Rc::clone(timers),
        spans: Rc::default(),
        reports: world.clone(),
    }
}

struct Stage {
    log: Arc<Log>,
    clock: Rc<ManualClock>,
    timers: Rc<Timers>,
    background: Rc<TestBackground>,
    world: Rc<World>,
    /// The listeners of the feeds.
    listening: usize,
    spans: Rc<RequestSpans>,
    board_events: Rc<BoardEventBus>,
    phone: Arc<Phone>,
    session: Rc<BridgeSession>,
    router: Rc<CapabilityRouter>,
    subscriptions: Rc<SubscriptionRegistry>,
    registrations: Arc<PushRegistrationStore>,
    disk: Arc<MemoryDisk>,
    /// What the uploads run on. Its time passes by itself.
    runtime: Runtime,
    requests: usize,
}

impl Stage {
    fn new(facts: Value, granted: &[String], files: &BTreeMap<String, String>) -> Self {
        let log = Arc::new(Log::default());
        let (clock, timers) = ManualClock::with_timers();
        let words = SpawnProgress::new(Rc::clone(&timers), Rc::new(|_, _| {}));
        let world = World::new(facts, Arc::clone(&log), Rc::clone(&words));
        let board_events = Rc::new(BoardEventBus::new());
        let background: Rc<TestBackground> = Rc::default();
        let spans = Rc::new(RequestSpans::default());
        let disk = MemoryDisk::with(files);
        let runtime = runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .unwrap();
        let app = PhoneApp {
            board_events: Rc::clone(&board_events),
            spans: Rc::clone(&spans),
            ..app_of(
                &world,
                &disk,
                &background,
                (&clock, &timers),
                runtime.handle(),
            )
        };
        let spawn_feed = SpawnProgressFeed::new(
            Box::new(|_| Ok(Some("p1".to_owned()))),
            Rc::clone(&timers),
            world.clone(),
        );
        spawn_feed.start(&words);
        let line = Rc::clone(&world);
        let queue_feed = QueuePlaceFeed::new(
            Box::new(move || Ok(line.queue().unwrap())),
            Rc::clone(&timers),
            world.clone(),
        );
        queue_feed.start(world.events());
        let registrations = Arc::new(PushRegistrationStore::new(
            Path::new("/config"),
            disk.clone(),
            disk.clone(),
            log.clone(),
        ));
        let subscriptions = Rc::new(SubscriptionRegistry::default());
        let router = Rc::new(CapabilityRouter::new(
            Arc::new(VerbReports(Arc::clone(&log))),
            Rc::new(PlainFacts),
        ));
        let own = Rc::clone(&subscriptions);
        register_capability_handlers(
            &router,
            HandlerParts {
                app,
                registrations: Arc::clone(&registrations),
                spawn_progress: spawn_feed,
                queue_places: queue_feed,
                subscriptions_of: Rc::new(move |_| Rc::clone(&own)),
            },
        );
        let (phone, session) = Phone::connect(&log, granted, &background);
        let world_listeners = world.events().listener_count();
        Self {
            log,
            clock,
            timers,
            background,
            world,
            listening: world_listeners,
            spans,
            board_events,
            phone,
            session,
            router,
            subscriptions,
            registrations,
            disk,
            runtime,
            requests: 0,
        }
    }

    /// Lets everything that waits for nothing go on.
    fn settle(&self) {
        for _ in 0..10 {
            let inside = self.runtime.enter();
            self.background.run();
            drop(inside);
            self.runtime
                .block_on(async { sleep(Duration::from_millis(1)).await });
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
                let mut answer = serde_json::to_value(answer).unwrap();
                if let Some(screen) = answer.pointer_mut("/payload/scrollback") {
                    let length = length(screen.as_str().unwrap());
                    if length > 1000 {
                        *screen = json!(format!("{length} characters"));
                    }
                }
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
                    // As the recorder's timers: the time passes first, and then they run.
                    self.clock.block(100);
                    self.timers.run_due();
                    self.settle();
                }
            }
            "gives" => self.world.answer(Ok(values[0].clone())),
            "fails" => self.world.answer(Err(match text(0) {
                "sign-in" => ChecksFailure::SignInRequired(format!(
                    "Connect {} in Backlog > Import Tasks.",
                    text(1)
                )),
                "unavailable" | "transient" => ChecksFailure::HostFailed,
                _ => ChecksFailure::Other(Caught::named("TypeError", text(1))),
            })),
            "certain" => self.world.is_certain(),
            "deletes" => self.disk.delete(text(0)),
            "registrations" => {
                let entries = self.registrations.list();
                let shown = entries.iter().map(|entry| {
                    let at: Timestamp = entry.registration.registered_at.parse().unwrap();
                    let mut shown = serde_json::to_value(entry).unwrap();
                    shown["registeredAt"] = at.as_millisecond().into();
                    shown
                });
                self.log
                    .note(json!({ "registrations": shown.collect::<Vec<_>>() }));
            }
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
                self.world.events().emit(&ManagerEvent::QueueChanged);
            }
            "emits" => {
                let event = manager_event(text(0), values[1].as_array().unwrap());
                self.world.events().emit(&event);
            }
            "spans" => {
                let spans = self.spans.take("phone-1", text(0));
                self.log.note(json!({ "spans": spans }));
            }
            "listeners" => {
                let listening = self.world.events().listener_count() - self.listening;
                self.log.note(json!({ "listeners": listening }));
            }
            "files-change" => self.world.files_change(text(0)),
            "link" => self
                .phone
                .link(values[0].as_bool().unwrap(), &self.background),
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

fn play_scripts(fixture: &str) {
    play_scripts_but(fixture, &[]);
}

/// Without the cases of these numbers: the answers to them are others since 0.77.0.
fn play_scripts_but(fixture: &str, changed: &[usize]) {
    for (number, case) in cases(fixture).into_iter().enumerate() {
        if changed.contains(&number) {
            continue;
        }
        let mut stage = Stage::new(
            case.argument(0),
            &case.argument::<Vec<String>>(1),
            case.files(),
        );
        let lines = LogLines {
            log: Arc::clone(&stage.log),
            starts: &[
                "Phone ",
                "read-stream/subscribe ",
                "move-task ",
                "Command Terminal ",
            ],
        };
        kangentic_port_fixtures::keep_every_line();
        tracing::subscriber::with_default(lines, || {
            for step in case.argument::<Vec<Vec<Value>>>(2) {
                stage.step(step[0].as_str().unwrap(), &step[1..]);
            }
            stage.subscriptions.dispose();
        });
        case.assert_returns(&stage.log.entries());
        if !case.files().is_empty() {
            case.assert_files(&stage.disk.files());
        }
    }
}

#[test]
fn boards() {
    play_scripts("read-board");
}

#[test]
fn workflow_facts() {
    play_scripts("workflow-facts");
}

#[test]
fn diffs() {
    play_scripts("read-diff");
}

#[test]
fn pull_request_checks() {
    play_scripts("pull-request-checks");
}

#[test]
fn opening_a_session() {
    play_scripts("read-stream-seed");
}

#[test]
fn screens_that_are_too_long() {
    play_scripts("read-stream-shrink");
}

#[test]
fn following_a_session() {
    play_scripts("read-stream-feed");
}

#[test]
fn conversations() {
    // The case of a Command Terminal. Each read says now where its conversation is ("newer/terminal-conversations").
    play_scripts_but("read-stream-transcript", &[6]);
}

#[test]
fn the_end_of_a_session() {
    // The two with a Command Terminal, for the same reason as in `conversations`.
    play_scripts_but("read-stream-end", &[4, 8]);
}

#[test]
fn keys_and_sizes() {
    play_scripts("interactive-terminal");
}

#[test]
fn answers_to_a_question() {
    play_scripts("answer-permission-prompt");
}

#[test]
fn messages() {
    play_scripts("send-user-message");
}

#[test]
fn moves() {
    play_scripts("move-task");
}

#[test]
fn moves_that_would_lose_work() {
    play_scripts("move-unsaved-work");
}

#[test]
fn several_boards() {
    play_scripts("newer/boards-read");
}

#[test]
fn moves_between_boards() {
    play_scripts("newer/boards-move");
}

#[test]
fn work_that_a_move_between_boards_would_lose() {
    play_scripts("newer/boards-unsaved-work");
}

#[test]
fn a_route_stays_on_its_board() {
    play_scripts("newer/boards-workflows");
}

#[test]
fn the_conversation_of_a_command_terminal() {
    play_scripts("newer/terminal-conversations");
}

#[test]
fn what_comes_while_a_conversation_is_read_for_the_first_time() {
    play_scripts("newer/first-read");
}

#[test]
fn starts() {
    play_scripts("start-session");
}

#[test]
fn pauses() {
    play_scripts("pause-session");
}

#[test]
fn command_terminals() {
    play_scripts("command-terminal");
}

#[test]
fn board_tools() {
    play_scripts("board-tool");
}

/// Only a file that is gone makes the upload unknown.
#[test]
fn a_file_that_cannot_be_read_is_a_failure_of_the_tool() {
    // Its last script sends one file and gives it to `create_task` with the fourth step.
    let case = cases("board-tool").pop().unwrap();
    let mut stage = Stage::new(
        case.argument(0),
        &case.argument::<Vec<String>>(1),
        case.files(),
    );
    for (number, step) in case
        .argument::<Vec<Vec<Value>>>(2)
        .iter()
        .take(4)
        .enumerate()
    {
        *stage.disk.read_fails.lock().unwrap() =
            (number == 3).then_some(io::ErrorKind::PermissionDenied);
        stage.step(step[0].as_str().unwrap(), &step[1..]);
    }
    let entries = stage.log.entries();
    let [.., reported, answered] = &entries[..] else {
        panic!("{entries:?}")
    };
    assert_eq!(reported["tags"], json!({ "verb": "board-tool-write" }));
    assert_eq!(answered["answers"]["ok"], false);
    assert_eq!(answered["answers"].get("code"), None);
    assert!(!entries.iter().any(|entry| entry.get("tool").is_some()));
}

#[test]
fn push_registrations() {
    play_scripts("register-push");
}

#[test]
fn uploads() {
    play_scripts("upload-attachment");
}

#[test]
fn which_tools_a_phone_may_use() {
    for case in cases("board-tool-allowlist") {
        let tool: String = case.argument(0);
        case.assert_returns(&json!({
            "known": is_known_mobile_board_tool(&tool),
            "read": is_board_tool_allowed(&tool, BoardToolAccess::Read),
            "write": is_board_tool_allowed(&tool, BoardToolAccess::Mutate),
        }));
    }
}

#[test]
fn every_tool_is_for_a_phone_or_left_out() {
    for tool in COMMANDS {
        let is_left_out = MOBILE_EXCLUDED_BOARD_TOOLS.contains(tool);
        assert_ne!(
            is_left_out,
            mobile_board_tool_access(tool).is_some(),
            "{tool}"
        );
    }
    assert!(
        MOBILE_EXCLUDED_BOARD_TOOLS
            .iter()
            .all(|tool| COMMANDS.contains(tool))
    );
}

#[test]
fn start_blocked_reasons() {
    for case in cases("start-blocked-reasons") {
        let sessions: Vec<Session> = case.argument(0);
        let live: Vec<String> = case.argument(1);
        let live = live.iter().map(String::as_str).collect();
        let reasons: BTreeMap<_, _> = start_blocked_reasons_of(&sessions, &live)
            .into_iter()
            .collect();
        let reasons: Vec<_> = reasons.into_iter().collect();
        case.assert_returns(&reasons);
    }
}
