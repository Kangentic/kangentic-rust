//! The helper, against the original run through the same scripts (`fixtures/helper-script.ts`).
#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

mod support;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_port_fixtures::load;
use kangentic_remote_link::Later;
use kangentic_remote_link::connection::{Clock, StreamEvent};
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::helper::helper_server::{
    CoreEvents, HelperOutside, HelperServer, HelperServerOptions, PtyCore,
};
use kangentic_remote_link::helper::host_files::{FileKind, HostFiles};
use kangentic_remote_link::link::remote_link::Answer;
use kangentic_remote_link::link::{PortInput, RendererPort};
use kangentic_remote_link::protocol::messages::{PortMessage, PtyCommand, PtyEvent};
use kangentic_remote_link::protocol::resume_endpoint::{
    ConnectionId, EndpointLimits, EndpointOptions, Event, GapDirection, ProtocolRange,
    ResumeEndpoint, Role,
};
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value, json};
use support::programs::FakePrograms;
use support::wire::{Cut, wire};
use support::{DiskStep, MemoryFiles, type_exit_steps};
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, interval_at, sleep};

/// `support::START_MS`, as a clock tells it.
const START: u64 = 1_000_000;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Setting {
    env: Option<IndexMap<String, String>>,
    home: Option<String>,
    program_directory: Option<String>,
    max_split_message_bytes: Option<usize>,
    keeps_bytes: Option<usize>,
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Step {
    App {
        app: String,
        identity: Map<String, Value>,
        role: Option<String>,
    },
    Connect {
        app: String,
    },
    Drop {
        app: String,
    },
    Say {
        app: String,
        message: Value,
        text: Option<String>,
    },
    Answer {
        method: String,
        #[serde(default, deserialize_with = "with_null")]
        result: Option<Value>,
        error: Option<CoreError>,
    },
    AnswerLong {
        method: String,
        letters: usize,
        #[serde(default)]
        in_object: bool,
    },
    Replay {
        request_id: u64,
        letters: usize,
    },
    Post {
        message: PortMessage,
    },
    Event {
        event: PtyEvent,
    },
    AltScreen {
        sessions: HashSet<String>,
    },
    Look,
    Dispose,
    Advance {
        ms: u64,
    },
    #[serde(untagged)]
    Disk(DiskStep),
}

/// A `null` that is there is a value.
fn with_null<'de, D: Deserializer<'de>>(value: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(value).map(Some)
}

#[derive(Deserialize)]
struct CoreError {
    message: String,
    code: Option<String>,
}

/// What the script brought about, each list in order.
#[derive(Clone)]
struct Trace {
    disk: MemoryFiles,
    did: Arc<Mutex<Vec<Value>>>,
    heard: Arc<Mutex<Vec<Value>>>,
}

impl Trace {
    fn note(&self, list: &Mutex<Vec<Value>>, facts: Value) {
        let mut entry = Map::from_iter([("at".to_owned(), ((self.clock())() - START).into())]);
        if let Value::Object(facts) = facts {
            entry.extend(facts);
        }
        list.lock().unwrap().push(entry.into());
    }

    fn did(&self, facts: Value) {
        self.note(&self.did, facts);
    }

    fn heard(&self, facts: Value) {
        self.note(&self.heard, facts);
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a small whole number"
    )]
    fn clock(&self) -> Clock {
        let disk = self.disk.clone();
        Arc::new(move || disk.now_ms() as u64)
    }
}

/// The core, whose part the script plays.
struct PlayedCore {
    trace: Trace,
    waiting: Mutex<VecDeque<(String, oneshot::Sender<Answer>)>>,
    port: Mutex<Option<Arc<dyn RendererPort>>>,
    alt_screen: Mutex<HashSet<String>>,
}

impl PlayedCore {
    fn answer(&self, method: &str, answer: Answer) {
        let mut waiting = self.waiting.lock().unwrap();
        let index = waiting
            .iter()
            .position(|(asked, _)| asked == method)
            .unwrap();
        let (_, oldest) = waiting.remove(index).unwrap();
        drop(waiting);
        oldest.send(answer).unwrap();
    }

    fn post(&self, message: PortMessage) {
        let port = self.port.lock().unwrap().clone();
        port.unwrap().post_message(message);
    }
}

impl PtyCore for PlayedCore {
    fn handle_command(&self, command: PtyCommand) {
        self.trace.did(json!({ "command": command }));
    }

    fn handle_request(&self, method: &str, params: Value) -> Later<Answer> {
        self.trace.did(json!({ "asked": method, "params": params }));
        let (answer, waits) = oneshot::channel();
        self.waiting
            .lock()
            .unwrap()
            .push_back((method.to_owned(), answer));
        Box::pin(async move {
            waits
                .await
                .unwrap_or_else(|_| Err(RemoteError::new("the script is over")))
        })
    }

    fn attach_renderer_port(&self, renderer_id: u64, port: Arc<dyn RendererPort>) {
        self.trace.did(json!({ "attached": renderer_id }));
        let trace = self.trace.clone();
        port.listen(Box::new(move |input| {
            if let PortInput::Message(message) = input {
                trace.did(json!({ "port": message }));
            }
        }));
        *self.port.lock().unwrap() = Some(port);
    }

    fn sessions_in_alt_screen(&self) -> HashSet<String> {
        self.alt_screen.lock().unwrap().clone()
    }
}

/// `shown` of the fixture.
fn shown(text: &[u8]) -> String {
    if text.len() > 200 {
        format!("{} #{:x}", text.len(), crc32fast::hash(text))
    } else {
        text.iter().map(|byte| char::from(*byte)).collect()
    }
}

/// `shown(raw.toString('latin1'))`, whose checksum is of that text as UTF-8.
fn shown_raw(raw: &[u8]) -> String {
    let text: String = raw.iter().map(|byte| char::from(*byte)).collect();
    if raw.len() > 200 {
        format!("{} #{:x}", raw.len(), crc32fast::hash(text.as_bytes()))
    } else {
        text
    }
}

/// An app: the stream it keeps, whatever connection carries it.
struct App {
    name: String,
    endpoint: Mutex<ResumeEndpoint>,
    cut: Mutex<Option<Cut>>,
    trace: Trace,
}

impl App {
    fn with<T>(&self, change: impl FnOnce(&mut ResumeEndpoint, u64) -> T) -> T {
        let now = (self.trace.clock())();
        let mut endpoint = self.endpoint.lock().unwrap();
        let given = change(&mut endpoint, now);
        while let Some(event) = endpoint.next_event(now) {
            let facts = match event {
                Event::Message { json, raw } => {
                    let json = json.unwrap();
                    let text = json.to_string();
                    let mut facts = json!({
                        "json": if text.len() > 1000 { shown(text.as_bytes()).into() } else { json },
                    });
                    if !raw.is_empty() {
                        facts["raw"] = shown_raw(&raw).into();
                    }
                    facts
                }
                Event::Attached { .. } => json!({ "attached": true }),
                Event::Detached { reason, .. } => json!({ "detached": reason }),
                Event::Gap(gap) => json!({ "gap": {
                    "direction": if gap.direction == GapDirection::Incoming { "incoming" } else { "outgoing" },
                    "lostFrom": gap.lost_from,
                    "lostTo": gap.lost_to,
                    "cause": gap.cause.as_str(),
                } }),
                Event::Vet(_) | Event::ProtocolFault(_) => unreachable!("an app vets nobody"),
            };
            let mut heard = json!({ "app": self.name });
            heard
                .as_object_mut()
                .unwrap()
                .extend(facts.as_object().unwrap().clone());
            self.trace.heard(heard);
        }
        given
    }

    async fn run_connection(
        self: Arc<Self>,
        id: ConnectionId,
        mut input: mpsc::Receiver<StreamEvent>,
    ) {
        let every = EndpointLimits::default().tick_interval();
        let mut ticks = interval_at(Instant::now() + every, every);
        while self.with(|endpoint, _| endpoint.holds(id)) {
            tokio::select! {
                event = input.recv() => self.with(|endpoint, _| match event.unwrap() {
                    StreamEvent::Data(bytes) => endpoint.receive(id, &bytes),
                    StreamEvent::Ended => endpoint.stream_ended(id),
                    StreamEvent::Closed => endpoint.stream_closed(id),
                    StreamEvent::Failed(message) => endpoint.stream_failed(id, &message),
                }),
                _ = ticks.tick() => self.with(|endpoint, now| endpoint.tick(id, now)),
            }
        }
    }
}

struct World {
    trace: Trace,
    core: Arc<PlayedCore>,
    events: CoreEvents,
    helper: HelperServer,
    apps: HashMap<String, Arc<App>>,
}

impl World {
    fn new(setting: Setting) -> Self {
        let disk = MemoryFiles::new();
        let trace = Trace {
            disk: disk.clone(),
            did: Arc::default(),
            heard: Arc::default(),
        };
        let core = Arc::new(PlayedCore {
            trace: trace.clone(),
            waiting: Mutex::default(),
            port: Mutex::default(),
            alt_screen: Mutex::default(),
        });
        let env = setting.env.unwrap_or_else(|| {
            [
                ("HOME", "/home/dev"),
                ("SHELL", "/bin/zsh"),
                ("PATH", "/usr/bin"),
            ]
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .into()
        });
        let outside = HelperOutside {
            files: Arc::new(disk),
            programs: Arc::new(FakePrograms::default()),
            write_exit_steps: Arc::new(type_exit_steps),
            fish_start_args: vec!["--features=no-query-term".to_owned()],
        };
        let home = setting.home.unwrap_or_else(|| "/home/dev".to_owned());
        let mut options = HelperServerOptions::new(home, env, 4242, trace.clock(), outside);
        options.program_directory = setting.program_directory;
        if let Some(bytes) = setting.max_split_message_bytes {
            options.max_split_message_bytes = bytes;
        }
        if let Some(bytes) = setting.keeps_bytes {
            options.endpoint.retain_limit_bytes = bytes;
        }
        let told = trace.clone();
        options.log = Arc::new(move |line| told.did(json!({ "log": line })));
        let told = trace.clone();
        options.retire = Arc::new(move || told.did(json!({ "retired": true })));
        let mut events = None;
        let helper = HelperServer::new(options, |told| {
            events = Some(told);
            Arc::clone(&core) as Arc<dyn PtyCore>
        });
        Self {
            trace,
            core,
            events: events.unwrap(),
            helper,
            apps: HashMap::new(),
        }
    }

    fn run(&mut self, step: Step) {
        match step {
            Step::App {
                app,
                identity,
                role,
            } => {
                let endpoint = ResumeEndpoint::new(EndpointOptions {
                    role: if role.is_some() {
                        Role::Helper
                    } else {
                        Role::Link
                    },
                    protocol: ProtocolRange { min: 1, max: 1 },
                    identity,
                    vets_peers: false,
                    limits: EndpointLimits::default(),
                });
                let made = App {
                    name: app.clone(),
                    endpoint: Mutex::new(endpoint),
                    cut: Mutex::default(),
                    trace: self.trace.clone(),
                };
                self.apps.insert(app, Arc::new(made));
            }
            Step::Connect { app } => {
                let app = Arc::clone(&self.apps[&app]);
                let (app_side, helper_side, cut) = wire();
                self.helper.accept(helper_side);
                *app.cut.lock().unwrap() = Some(cut);
                let id = app.with(|endpoint, now| endpoint.attach(app_side.output, now));
                tokio::spawn(app.run_connection(id, app_side.input));
            }
            Step::Drop { app } => {
                if let Some(cut) = self.apps[&app].cut.lock().unwrap().take() {
                    cut.now();
                }
            }
            Step::Say { app, message, text } => {
                let raw = text.unwrap_or_default();
                self.apps[&app]
                    .with(|endpoint, now| endpoint.send(&message, raw.as_bytes(), now).unwrap());
            }
            Step::Answer {
                method,
                result,
                error,
            } => {
                let answer = error.map_or(Ok(result), |CoreError { message, code }| {
                    let error = RemoteError::new(message);
                    Err(match code {
                        Some(code) => error.with_code(code),
                        None => error,
                    })
                });
                self.core.answer(&method, answer);
            }
            Step::AnswerLong {
                method,
                letters,
                in_object,
            } => {
                let text = "x".repeat(letters);
                let result = if in_object {
                    json!({ "text": text })
                } else {
                    text.into()
                };
                self.core.answer(&method, Ok(Some(result)));
            }
            Step::Replay {
                request_id,
                letters,
            } => {
                let replay = json!({ "type": "scrollback", "requestId": request_id, "data": "x".repeat(letters) });
                self.core.post(serde_json::from_value(replay).unwrap());
                self.core.answer(
                    "getScrollbackForRenderer",
                    Ok(Some(json!({ "sentToPort": true }))),
                );
            }
            Step::Post { message } => self.core.post(message),
            Step::Event { event } => (self.events)(event),
            Step::AltScreen { sessions } => *self.core.alt_screen.lock().unwrap() = sessions,
            Step::Look => self.trace.did(json!({
                "connected": self.helper.connected(),
                "live": self.helper.live_session_count(),
                "snapshot": self.helper.snapshot(),
            })),
            Step::Dispose => self.helper.dispose(),
            Step::Advance { .. } => {}
            Step::Disk(step) => self.trace.disk.apply(&step),
        }
    }

    fn outcome(&self) -> Value {
        let left: Vec<Value> = self
            .trace
            .disk
            .entries()
            .into_iter()
            .filter(|(_, entry)| entry.kind != FileKind::Link && entry.bytes().len() <= 1000)
            .map(|(path, entry)| {
                let text = String::from_utf8(entry.bytes()).unwrap();
                let is_file = entry.kind == FileKind::File;
                json!([path, is_file.then(|| format!("{:o} {text}", entry.mode))])
            })
            .collect();
        json!({
            "did": *self.trace.did.lock().unwrap(),
            "heard": *self.trace.heard.lock().unwrap(),
            "log": self.trace.disk.log(),
            "left": left,
        })
    }
}

/// The paused clock moves only once nothing is left to do now, on a blocking thread too.
async fn pass(ms: u64) {
    for _ in 0..ms {
        sleep(Duration::from_millis(1)).await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_helper_does_what_the_original_does() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "helper-script") {
        let mut world = World::new(case.argument(0));
        for step in case.argument::<Vec<Step>>(1) {
            let ms = if let Step::Advance { ms } = step {
                ms
            } else {
                1
            };
            world.run(step);
            pass(ms).await;
        }
        sleep(Duration::from_micros(1)).await;
        let outcome = world.outcome();
        world.helper.dispose();
        case.assert_returns(&outcome);
    }
}
