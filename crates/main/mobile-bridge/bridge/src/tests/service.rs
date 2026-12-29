//! The whole phone link, through the steps of `fixtures/record/service.ts`.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use async_trait::async_trait;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_activity_tracking::Timers;
use kangentic_analytics::outside::Clock;
use kangentic_automations::app::Failure;
use kangentic_boards_shared::error::BoardError;
use kangentic_boards_shared::outside::{DecryptedText, SecretStore};
use kangentic_boards_shared::shared::secrets::SecretVault;
use kangentic_ipc_handlers::app::{SessionPathContext, Sessions, WatchedSessions};
use kangentic_mobile_bridge_relay::push::notifier::WorkflowCompleteNotice;
use kangentic_mobile_bridge_relay::push::registration_store::PushRegistrationStore;
use kangentic_protocol::capabilities::verbs::CapabilityVerb;
use kangentic_protocol::crypto::primitives::{bytes_to_hex, hex_to_bytes};
use kangentic_protocol::crypto::random::SystemRandom;
use kangentic_protocol::crypto::secretstream::FrameTag;
use kangentic_protocol::events::event::BoardChange;
use kangentic_protocol::pairing::qr::PairingQrPayload;
use kangentic_protocol::transport::TransportState;
use kangentic_pty_sessions::events::Events;
use kangentic_shared_types::{ActivityReason, ActivityState, Session, StoredCliTarget};
use kangentic_transition_engine::spawn_progress::SpawnProgress;
use kangentic_workflows::agent_app::Background;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::runtime::{self, Runtime};
use tokio::task::{spawn_blocking, yield_now};
use tokio::time::advance;

use super::logged::LogLines;
use super::phone::{VerbReports, app_of};
use super::quick_pair::{DESKTOP, PHONE, Watches, phone_file};
use super::relay::{Dialing, FakePushes, FakeRelay, desktop_keys, paired_id};
use super::world::{Worker, World, manager_event, read};
use crate::app::{PhoneApp, PhoneDiffs};
use crate::board_event_bus::{BoardChanged, BoardEventBus};
use crate::dev_quick_pair::dev_pairing_folder;
use crate::identity::{IdentityParts, IdentityStore};
use crate::phone_sessions::PhoneSessions;
use crate::report::caught_error;
use crate::roster_store::{RosterError, RosterParts, RosterStore};
use crate::service::push::{AutomationRequest, WaitingWorkflowTask};
use crate::service::{
    BridgeContext, BridgeNotice, BridgeUsage, DevPairingParts, GrantError, MobileBridge,
    MobileBridgeConfig, MobileBridgeParts, PairingStart,
};
use crate::session::forced_redial_reason::ForcedRedialReason;
use crate::testing::{
    FakeSecretStore, Log, ManualClock, MemoryDisk, PlainFacts, TestBackground, cases,
};

impl Sessions for World {
    fn list(&self) -> Vec<Session> {
        PhoneSessions::list(self)
    }

    fn get(&self, session_id: &str) -> Option<Session> {
        self.session(session_id)
    }

    fn agent_name(&self, _: &str) -> Option<String> {
        panic!("the phone link asks for no agent's name")
    }

    fn cli_target(&self, _: &str) -> Option<StoredCliTarget> {
        panic!("the phone link asks for no agent's program")
    }

    fn home_account_id(&self, _: &str) -> Option<String> {
        panic!("the phone link asks for no login")
    }

    fn path_context(&self, _: &str) -> Option<SessionPathContext> {
        panic!("the phone link asks for no folder")
    }

    fn reported_plan_mode(&self, _: &str) -> Option<bool> {
        panic!("the phone link asks for no plan mode")
    }

    fn end_command_terminal(&self, _: &str) {
        panic!("the notifications end no terminal")
    }

    fn end_shell_pane(&self, _: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        panic!("the notifications end no shell")
    }
}

impl WatchedSessions for World {
    fn events(&self) -> &Events {
        PhoneSessions::events(self)
    }

    fn activity(&self) -> IndexMap<String, ActivityState> {
        self.activities()
    }

    fn activity_reason(&self, session_id: &str) -> Option<ActivityReason> {
        PhoneSessions::activity_reason(self, session_id)
    }
}

/// The key store as the script has it: there, closed, or gone.
struct ScriptedSecrets(Arc<Worker>, FakeSecretStore);

#[async_trait]
impl SecretStore for ScriptedSecrets {
    fn is_ready(&self) -> bool {
        self.0.fact("secure") != "gone"
    }

    async fn is_available(&self) -> bool {
        self.0.fact("secure") != false
    }

    async fn encrypt(&self, text: &str) -> Result<Vec<u8>, BoardError> {
        // The script speaks of the keys. On Linux the vault first encrypts a probe, which would take the answer.
        let sealing = if text.contains("staticSecretKeyHex") {
            self.0.fact("sealing")
        } else {
            Value::Null
        };
        match sealing.as_str() {
            Some("waits") => self.0.given().await,
            Some("gone") => return Err(BoardError::Other("the database is gone".to_owned())),
            _ => {}
        }
        self.1.encrypt(text).await
    }

    async fn decrypt(&self, bytes: &[u8]) -> Result<DecryptedText, BoardError> {
        self.1.decrypt(bytes).await
    }
}

/// The script's time as a date.
struct ScriptDate(Arc<Log>);

impl Clock for ScriptDate {
    fn now(&self) -> i64 {
        self.0.now().try_into().unwrap()
    }
}

struct Counted(Arc<Log>);

impl BridgeUsage for Counted {
    fn bridge_used(&self) {
        self.0.note(json!({ "counts": "mobile_bridge" }));
    }

    fn forced_redial(&self, reason: ForcedRedialReason) {
        let props = json!({ "reason": reason.as_str() });
        self.0
            .note(json!({ "counts": "mobile_bridge_forced_redial", "props": props }));
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Config {
    enabled: bool,
    relay_url: String,
}

impl From<Config> for MobileBridgeConfig {
    fn from(config: Config) -> Self {
        Self {
            enabled: config.enabled,
            relay_url: config.relay_url,
        }
    }
}

fn verbs(names: &Value) -> Vec<CapabilityVerb> {
    let names = names.as_array().unwrap().iter();
    names
        .map(|name| CapabilityVerb::from_wire(name.as_str().unwrap()).unwrap())
        .collect()
}

struct Stage {
    log: Arc<Log>,
    clock: Rc<ManualClock>,
    timers: Rc<Timers>,
    background: Rc<TestBackground>,
    runtime: Runtime,
    disk: Arc<MemoryDisk>,
    world: Rc<World>,
    board_events: Rc<BoardEventBus>,
    relay: Rc<FakeRelay>,
    bridge: Rc<MobileBridge>,
    /// The code on the screen.
    code: Rc<RefCell<Option<PairingQrPayload>>>,
    requests: usize,
    is_attached: Cell<bool>,
    is_over: Cell<bool>,
    _told: Box<dyn Any>,
}

impl Stage {
    fn new(
        facts: Value,
        config: Config,
        files: &BTreeMap<String, String>,
        dev_watches: Option<Rc<Watches>>,
    ) -> Self {
        let log = Arc::new(Log::default());
        let (clock, timers) = ManualClock::with_timers();
        let words = SpawnProgress::new(Rc::clone(&timers), Rc::new(|_, _| {}));
        let world = World::new(facts, Arc::clone(&log), words);
        let background: Rc<TestBackground> = Rc::default();
        let disk = MemoryDisk::with(files);
        let runtime = runtime::Builder::new_current_thread()
            .enable_time()
            // One after the other, so what is asked for last is done when all of it is.
            .max_blocking_threads(1)
            .start_paused(true)
            .build()
            .unwrap();
        let date = Arc::new(ScriptDate(Arc::clone(&log)));
        let secrets = ScriptedSecrets(world.worker(), FakeSecretStore::default());
        let vault = Arc::new(SecretVault::new(Arc::new(secrets)));
        let folder = PathBuf::from("/config");
        let relay = Rc::new(FakeRelay::new(&log));
        let parts = MobileBridgeParts {
            identities: Rc::new(IdentityStore::new(IdentityParts {
                config_folder: folder.clone(),
                vault: Arc::clone(&vault),
                secret_files: disk.clone(),
                files: disk.clone(),
                random: Arc::new(SystemRandom),
                clock: date.clone(),
            })),
            vault,
            roster: Arc::new(RosterStore::new(RosterParts {
                config_folder: folder.clone(),
                files: disk.clone(),
                writes: disk.clone(),
                secret_files: disk.clone(),
                reports: log.clone(),
                clock: date.clone(),
            })),
            registrations: Arc::new(PushRegistrationStore::new(
                &folder,
                disk.clone(),
                disk.clone(),
                log.clone(),
            )),
            relay: relay.clone(),
            wake_channel: Arc::new(FakePushes(Arc::clone(&log))),
            usage: Rc::new(Counted(Arc::clone(&log))),
            dev_pairing: dev_watches.map(|watches| DevPairingParts {
                folder: dev_pairing_folder(Path::new("/project")),
                files: disk.clone(),
                writes: disk.clone(),
                watches,
            }),
            reports: log.clone(),
            phone_reports: world.clone(),
            verb_reports: Arc::new(VerbReports(Arc::clone(&log))),
            facts: Rc::new(PlainFacts),
            random: Arc::new(SystemRandom),
            clock: date,
            app_clock: clock.clone(),
            timers: Rc::clone(&timers),
            background: background.clone(),
            runtime: runtime.handle().clone(),
        };
        let bridge = MobileBridge::new(config.into(), parts);
        let (told, phones) = (Arc::clone(&log), Rc::clone(&relay));
        let listening = bridge.on_notice(move |notice| told.note(told_of(notice, &phones)));
        Self {
            log,
            clock,
            timers,
            background,
            runtime,
            disk,
            world,
            board_events: Rc::new(BoardEventBus::new()),
            relay,
            bridge,
            code: Rc::default(),
            requests: 0,
            is_attached: Cell::new(false),
            is_over: Cell::new(false),
            _told: Box::new(listening),
        }
    }

    /// Lets everything that waits for nothing go on.
    fn settle(&self) {
        for _ in 0..10 {
            self.background.run();
            self.runtime.block_on(async {
                for _ in 0..5 {
                    yield_now().await;
                }
                spawn_blocking(|| {}).await.unwrap();
            });
        }
    }

    fn wait(&self, milliseconds: u64, step: u64) {
        for _ in 0..milliseconds.div_ceil(step) {
            self.log.pass(step);
            // As the recorder's timers: the time passes first, and then they run.
            self.clock.block(step);
            self.timers.run_due();
            self.runtime.block_on(advance(Duration::from_millis(step)));
            self.settle();
        }
    }

    fn dispose(&self) {
        let is_first = !self.is_over.replace(true);
        self.bridge.dispose();
        // The original has a watcher of folders from the start. The port gets it with the app.
        if is_first && !self.is_attached.get() {
            self.world.close_all();
        }
    }

    fn attach(&self) {
        self.is_attached.set(true);
        let app = PhoneApp {
            board_events: Rc::clone(&self.board_events),
            ..app_of(
                &self.world,
                &self.disk,
                &self.background,
                (&self.clock, &self.timers),
                self.runtime.handle(),
            )
        };
        self.bridge.attach_context(BridgeContext {
            app,
            watched_sessions: self.world.clone(),
            spawn_progress: Rc::clone(&self.world.words),
        });
    }

    fn pair(&self) {
        let (bridge, log, code) = (
            Rc::clone(&self.bridge),
            Arc::clone(&self.log),
            Rc::clone(&self.code),
        );
        self.background.spawn(
            async move {
                match bridge.start_pairing().await {
                    Ok(PairingStart { qr_payload, qr_uri }) => {
                        log.note(json!({ "shows": {
                            "relay": qr_payload.relay_address, "until": qr_payload.expires_at,
                            "version": qr_payload.protocol_version, "uri": qr_uri.len(),
                        } }));
                        code.replace(Some(qr_payload));
                    }
                    Err(error) => threw(&log, &*error),
                }
            }
            .boxed_local(),
        );
    }

    fn attempt(&self, done: Result<(), RosterError>) {
        match done {
            Ok(()) => {}
            Err(RosterError::Refused(error)) => threw(&self.log, &error),
            Err(error) => panic!("{error}"),
        }
    }

    /// What the step does to one phone's connection.
    fn on_end(&mut self, what: &str, values: &[Value]) {
        let text = |at: usize| values[at].as_str().unwrap();
        let end = self.relay.end(text(0));
        match what {
            "dial-ends" => end.ends(Dialing::named(text(1))),
            "link" => end.set(TransportState::from_wire(text(1)).unwrap()),
            "answers" => end.answers(),
            "buffers" => end.buffers(read(&values[1])),
            "raw" => end.arrives(&hex_to_bytes(text(1)).unwrap()),
            "says-text" => end.says(text(1).as_bytes(), FrameTag::Message),
            "says-goodbye" => end.says(&[], FrameTag::Final),
            "asks" => {
                self.requests += 1;
                let request = json!({
                    "type": "capability-request", "requestId": format!("r{}", self.requests),
                    "verb": values[1], "payload": values[2],
                });
                end.says(request.to_string().as_bytes(), FrameTag::Message);
            }
            other => panic!("no step is called {other}"),
        }
    }

    fn step(&mut self, what: &str, values: &[Value]) {
        let text = |at: usize| values[at].as_str().unwrap();
        let id = |at: usize| match text(at) {
            "paired" => paired_id(),
            id => id.to_owned(),
        };
        let bridge = Rc::clone(&self.bridge);
        match what {
            "attach" => self.attach(),
            "config" => bridge.reconcile(read::<Config>(&values[0]).into()),
            "status" => {
                let status = bridge.status();
                let desktop = bytes_to_hex(&desktop_keys().public_key);
                let keys = match &status.identity_fingerprint {
                    None => "none",
                    Some(key) if *key == desktop => "known",
                    Some(_) => "new",
                };
                let mut status = serde_json::to_value(status).unwrap();
                status
                    .as_object_mut()
                    .unwrap()
                    .shift_remove("identityFingerprint");
                status["keys"] = json!(keys);
                self.log.note(json!({ "status": status }));
            }
            "devices" => self.log.note(json!({ "devices": bridge.devices() })),
            "now" => self.world.change(&values[0]),
            "wait" => {
                let step = values.get(1).and_then(Value::as_u64).unwrap_or(100);
                self.wait(values[0].as_u64().unwrap(), step);
            }
            "gives" => self.world.answer(Ok(values[0].clone())),
            "dials" => *self.relay.dials.lock().unwrap() = Dialing::named(text(0)),
            "rename" => self.attempt(bridge.rename_device(&id(0), text(1))),
            "revoke" => self.attempt(bridge.revoke_device(&id(0))),
            "grant" => match bridge.set_device_capabilities(&id(0), &verbs(&values[1])) {
                Err(GrantError::Projects(error)) => threw(&self.log, &*error),
                Err(GrantError::Roster(error)) => self.attempt(Err(error)),
                Ok(()) => {}
            },
            "pair" => self.pair(),
            "cancel" => bridge.cancel_pairing(values.first().and_then(Value::as_str)),
            "scans" => {
                let code = self.code.borrow();
                self.relay
                    .end("pairing")
                    .scans(code.as_ref().unwrap(), text(0));
            }
            "confirms" => self.relay.end("pairing").confirms_pairing(),
            "resume" => bridge.resume_all_sessions("the computer woke up"),
            "probe" => bridge.probe_all_presence("screen unlocked"),
            // The original has a watcher of folders from the start. The port gets it with the app.
            "releases" if !self.is_attached.get() => {
                self.log.note(json!({ "releasesUnder": text(0) }))
            }
            "releases" => bridge.release_diff_handles_under(text(0)),
            "terminals" => {
                let terminals = self.world.terminals.borrow().clone().unwrap();
                self.log.note(json!({
                    "terminal": text(0),
                    "sizeHeld": terminals.is_size_held(text(0)),
                    "streamed": terminals.has_stream_subscriber(text(0)),
                    "all": bridge.terminal_streamed_session_ids(),
                }));
            }
            "emits" => {
                let event = manager_event(text(0), values[1].as_array().unwrap());
                PhoneSessions::events(&*self.world).emit(&event);
            }
            "board" => self.board_events.emit(&BoardChanged {
                project_id: text(0).to_owned(),
                change: BoardChange::from_wire(text(1)).unwrap(),
                ids: read(&values[2]),
            }),
            "words" => self.world.words.callback(text(0))(text(1)),
            "workflow-task" => bridge.notify_workflow_task(WaitingWorkflowTask {
                project_id: read(&values[0]["projectId"]),
                task_id: read(&values[0]["taskId"]),
                detail: read(&values[0]["detail"]),
                waiting_session_id: read(&values[0]["waitingSessionId"]),
            }),
            "workflow-complete" => bridge.notify_workflow_complete(WorkflowCompleteNotice {
                project_id: read(&values[0]["projectId"]),
                workflow_id: read(&values[0]["workflowId"]),
                title: read(&values[0]["title"]),
                task_count: read(&values[0]["taskCount"]),
            }),
            "automation" => bridge.notify_automation(AutomationRequest {
                project_id: read(&values[0]["projectId"]),
                task_id: read(&values[0]["taskId"]),
                title: read(&values[0]["title"]),
                body: read(&values[0]["body"]),
            }),
            "deletes" => self.disk.delete(text(0)),
            "listeners" => {
                let count = PhoneSessions::events(&*self.world).listener_count();
                self.log.note(json!({ "listeners": count }));
            }
            // The settings change before the service gets to what the phone said.
            "goodbye-and-config" => {
                let phone = self.relay.end(text(0));
                phone.says(&[], FrameTag::Final);
                self.background.run();
                bridge.reconcile(read::<Config>(&values[1]).into());
            }
            "dispose" => self.dispose(),
            _ => self.on_end(what, values),
        }
        self.settle();
    }
}

fn threw(log: &Log, error: &(dyn Error + 'static)) {
    let name = caught_error(error, &PlainFacts).error().name.clone();
    log.note(json!({ "threw": name, "message": error.to_string() }));
}

/// A notice as the recorder writes it.
fn told_of(notice: &BridgeNotice, relay: &FakeRelay) -> Value {
    match notice {
        BridgeNotice::StateChanged => json!({ "tells": "stateChanged" }),
        BridgeNotice::TerminalStreamsChanged(ids) => {
            json!({ "tells": "terminalStreamsChanged", "value": ids })
        }
        BridgeNotice::PairingSas(shown) => json!({
            "tells": "pairingSas",
            "agrees": shown.digits == relay.end("pairing").digits(),
            "phone": shown.phone_static_public_key_hex,
        }),
        BridgeNotice::PairingConfirmed(paired) => {
            json!({ "tells": "pairingConfirmed", "value": paired })
        }
        BridgeNotice::PairingEnded(ended) => json!({ "tells": "pairingEnded", "value": ended }),
    }
}

/// How a line of the log begins that the recorder notes.
const LOGGED: [&str; 6] = [
    "device ",
    "Device ",
    "slow request ",
    "response to ",
    "the computer woke up: ",
    "screen unlocked: ",
];

fn play_scripts(fixture: &str) {
    for case in cases(fixture) {
        let mut stage = Stage::new(case.argument(0), case.argument(2), case.files(), None);
        let lines = LogLines {
            log: Arc::clone(&stage.log),
            starts: &LOGGED,
        };
        kangentic_port_fixtures::keep_every_line();
        tracing::subscriber::with_default(lines, || {
            // Outside of it a timer would read the real clock.
            let handle = stage.runtime.handle().clone();
            let _inside = handle.enter();
            for step in case.argument::<Vec<Vec<Value>>>(3) {
                stage.step(step[0].as_str().unwrap(), &step[1..]);
            }
            stage.dispose();
        });
        case.assert_returns(&stage.log.entries());
        case.assert_files(&stage.disk.files());
    }
}

#[test]
fn links() {
    play_scripts("service-links");
}

#[test]
fn pairings() {
    play_scripts("service-pairing");
}

#[test]
fn notifications() {
    play_scripts("service-push");
}

/// A phone is added on the relay's thread, so a cancel can come meanwhile. In the original the two never meet.
#[test]
fn a_phone_that_is_added_during_a_cancel_is_still_told_of() {
    let config = Config {
        enabled: true,
        relay_url: "wss://relay.example.com".to_owned(),
    };
    let mut stage = Stage::new(json!({}), config, &BTreeMap::new(), None);
    let handle = stage.runtime.handle().clone();
    let _inside = handle.enter();
    stage.step("attach", &[]);
    stage.step("pair", &[]);
    stage.step("scans", &[json!("Phone")]);

    let (begins, begun) = mpsc::channel();
    let (goes_on, may_go_on) = mpsc::channel();
    let limit = Duration::from_secs(20);
    *stage.disk.before_write.lock().unwrap() = Some(Box::new(move || {
        begins.send(()).unwrap();
        may_go_on.recv_timeout(limit).unwrap();
    }));
    let phone = stage.relay.end("pairing");
    let adding = thread::spawn(move || phone.confirms_pairing());
    begun.recv_timeout(limit).unwrap();
    stage.bridge.cancel_pairing(None);
    goes_on.send(()).unwrap();
    adding.join().unwrap();
    stage.settle();

    let entries = stage.log.entries();
    let told: Vec<&str> = entries
        .iter()
        .filter_map(|entry| entry["tells"].as_str())
        .collect();
    assert!(
        told.ends_with(&["stateChanged", "pairingConfirmed"]),
        "{told:?}"
    );
    assert!(!told.contains(&"pairingEnded"), "{told:?}");
    assert_eq!(stage.bridge.devices()[0].display_name, "Phone");
    assert!(!stage.bridge.status().pairing_in_progress);
    assert!(entries.contains(&json!({ "at": 0, "closes": "pairing" })));
}

/// The recorder has `__KANGENTIC_DEV__` off, as a build for users has.
#[test]
fn a_development_build_pairs_the_phone_of_its_files() {
    let files = BTreeMap::from([(PHONE.to_owned(), phone_file("ab"))]);
    let watches = Rc::new(Watches::default());
    let config = |enabled| Config {
        enabled,
        relay_url: "wss://relay.example.com".to_owned(),
    };
    let stage = Stage::new(json!({}), config(false), &files, Some(Rc::clone(&watches)));
    let handle = stage.runtime.handle().clone();
    let _inside = handle.enter();

    stage.bridge.reconcile(config(false).into());
    stage.settle();
    assert!(!stage.disk.files().contains_key(DESKTOP));

    stage.bridge.reconcile(config(true).into());
    stage.settle();
    assert!(stage.disk.files()[DESKTOP].contains("wss://relay.example.com"));
    assert_eq!(stage.bridge.devices()[0].display_name, "Dev phone");
    assert_eq!(watches.open.get(), 1);

    stage.bridge.dispose();
    assert_eq!(watches.open.get(), 0);
}
