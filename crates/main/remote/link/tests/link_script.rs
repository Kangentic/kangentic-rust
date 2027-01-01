//! The link and the hub, against the originals run through the same scripts (`fixtures/link-script.ts`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use indexmap::IndexMap;
use kangentic_port_fixtures::load;
use kangentic_remote_link::Millis;
use kangentic_remote_link::connection::{Awaited, Clock, Connect, StreamEvent};
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::link::link_hub::{
    CommandRoute, HubOutput, LinkHub, RequestRoute, Routes,
};
use kangentic_remote_link::link::remote_link::{
    LinkOutput, Reconnect, Rejoined, RemoteLink, RemoteLinkIdentity, RemoteLinkOptions,
};
use kangentic_remote_link::link::{PortInput, PortListener, RendererPort};
use kangentic_remote_link::protocol::messages::{
    HelperMethod, PortMessage, PtyCommand, RemoteSessionRoute,
};
use kangentic_remote_link::protocol::resume_endpoint::{
    ConnectionId, EndpointLimits, EndpointOptions, Event, GapDirection, ProtocolRange,
    ResumeEndpoint, Role,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::sync::oneshot;
use tokio::time::{Instant, interval_at, sleep};

use crate::support;

use support::wire::{Cut, brings, oversized_frame, wire};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Setting {
    #[serde(default)]
    hub: bool,
    initial_delay_ms: Option<u64>,
    max_delay_ms: Option<u64>,
    request_timeout_ms: Option<u64>,
    host_keeps_bytes: Option<usize>,
}

#[derive(Deserialize)]
struct HostStep {
    #[serde(default = "the_host")]
    host: String,
    #[serde(flatten)]
    step: Step,
}

fn the_host() -> String {
    "host".to_owned()
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Step {
    Start,
    Stop,
    Redial,
    Shutdown,
    RemoveHost,
    ShutdownHub,
    AddHost {
        #[serde(default)]
        sessions: Vec<RemoteSessionRoute>,
    },
    Hold {
        sessions: Vec<RemoteSessionRoute>,
    },
    Rejoin {
        r#as: String,
        sessions: Vec<RemoteSessionRoute>,
    },
    Adopt {
        r#as: String,
        sessions: Vec<RemoteSessionRoute>,
    },
    Post {
        command: PtyCommand,
    },
    Request {
        r#as: String,
        method: String,
        params: Value,
        timeout_ms: Option<u64>,
    },
    Helper {
        r#as: String,
        method: String,
        params: Value,
        raw: Option<String>,
        timeout_ms: Option<u64>,
    },
    Large {
        r#as: String,
        param_bytes: usize,
        raw_bytes: usize,
    },
    Port {
        renderer: u64,
    },
    ClosePort {
        renderer: u64,
    },
    PortMessage {
        renderer: u64,
        message: PortMessage,
    },
    Say {
        message: Value,
        text: Option<String>,
        hex: Option<String>,
    },
    Snapshot {
        answer: Option<Value>,
    },
    Restart {
        started_at: Value,
    },
    Drop,
    Reach {
        reachable: bool,
    },
    HoldDials {
        held: bool,
    },
    Owns {
        command: Option<PtyCommand>,
        method: Option<String>,
        params: Option<Value>,
    },
    Look {
        session: String,
    },
    Advance {
        ms: u64,
    },
}

/// `COMMAND_ROUTES`, for the commands of the scripts.
fn command_route(kind: &str) -> Option<CommandRoute> {
    Some(match kind {
        "write" | "kill" => CommandRoute::ByPty,
        "setActivity" => CommandRoute::BySession,
        "removeSession" => CommandRoute::CoreAndSession,
        "setRendererFocus" | "forgetRenderer" | "setTapped" => CommandRoute::EveryHost,
        "cliStop" | "shutdown" => CommandRoute::Core,
        _ => return None,
    })
}

/// `REQUEST_ROUTES`, for the requests of the scripts.
fn request_route(method: &str) -> Option<RequestRoute> {
    Some(match method {
        "spawn" => RequestRoute::Spawn,
        "getScrollback" | "getScrollbackForRenderer" => RequestRoute::BySession,
        "drainWrites" => RequestRoute::ByPty,
        "getDiagnostics" | "ping" => RequestRoute::Core,
        "remote" => RequestRoute::Router,
        _ => return None,
    })
}

/// What the script brought about, each list in order.
#[derive(Clone)]
struct Trace {
    began: Instant,
    lists: Arc<Mutex<HashMap<&'static str, Vec<Value>>>>,
}

impl Trace {
    fn at(&self) -> Millis {
        Millis::try_from(self.began.elapsed().as_millis()).unwrap()
    }

    fn note(&self, list: &'static str, facts: Value) {
        let mut entry = Map::from_iter([("at".to_owned(), self.at().into())]);
        if let Value::Object(facts) = facts {
            entry.extend(facts);
        }
        self.lists
            .lock()
            .unwrap()
            .entry(list)
            .or_default()
            .push(entry.into());
    }

    fn list(&self, name: &str) -> Vec<Value> {
        self.lists
            .lock()
            .unwrap()
            .get(name)
            .cloned()
            .unwrap_or_default()
    }

    fn clock(&self) -> Clock {
        let trace = self.clone();
        Arc::new(move || 1_000_000 + trace.at())
    }
}

/// One run of the program on a host: the stream it keeps, whatever connection carries it.
struct Program {
    host: String,
    endpoint: Mutex<ResumeEndpoint>,
    answer: Arc<Mutex<Option<Value>>>,
    trace: Trace,
}

impl Program {
    fn with<T>(&self, change: impl FnOnce(&mut ResumeEndpoint, Millis) -> T) -> T {
        let now = (self.trace.clock())();
        let mut endpoint = self.endpoint.lock().unwrap();
        let given = change(&mut endpoint, now);
        while let Some(event) = endpoint.next_event(now) {
            if let Event::Message { json, raw } = event {
                self.hear(&mut endpoint, json.unwrap(), &raw, now);
            }
        }
        given
    }

    fn hear(&self, endpoint: &mut ResumeEndpoint, json: Value, raw: &Bytes, now: Millis) {
        let reply = (json["method"] == "snapshot")
            .then(|| self.answer.lock().unwrap().clone())
            .flatten()
            .map(|answer| json!({ "t": "reply", "id": json["id"], "ok": true, "result": answer }));
        let length = json.to_string().len();
        let mut heard = json!({
            "host": self.host,
            "json": if length > 2000 { length.into() } else { json },
        });
        if raw.len() > 100 {
            heard["raw"] = raw.len().into();
        } else if !raw.is_empty() {
            heard["raw"] = String::from_utf8_lossy(raw).into();
        }
        self.trace.note("heard", heard);
        if let Some(reply) = reply {
            endpoint.send(&reply, &[], now).unwrap();
        }
    }
}

struct Host {
    name: String,
    program: Arc<Program>,
    answer: Arc<Mutex<Option<Value>>>,
    cut: Option<Cut>,
    reachable: bool,
    dials_held: bool,
    waiting: Vec<oneshot::Sender<()>>,
}

fn program(
    name: &str,
    started_at: Value,
    setting: &Setting,
    answer: &Arc<Mutex<Option<Value>>>,
    trace: &Trace,
) -> Arc<Program> {
    let defaults = EndpointLimits::default();
    Arc::new(Program {
        host: name.to_owned(),
        endpoint: Mutex::new(ResumeEndpoint::new(EndpointOptions {
            role: Role::Helper,
            protocol: ProtocolRange { min: 1, max: 1 },
            identity: Map::from_iter([("startedAt".to_owned(), started_at)]),
            vets_peers: false,
            limits: EndpointLimits {
                retain_limit_bytes: setting
                    .host_keeps_bytes
                    .unwrap_or(defaults.retain_limit_bytes),
                ..defaults
            },
        })),
        answer: Arc::clone(answer),
        trace: trace.clone(),
    })
}

impl Host {
    fn new(name: &str, setting: &Setting, trace: &Trace) -> Arc<Mutex<Self>> {
        let empty = json!({
            "ownerEpoch": 1,
            "daemonPid": 100,
            "daemonStartedAt": "2026-01-01T00:00:00.000Z",
            "sessions": [],
        });
        let answer = Arc::new(Mutex::new(Some(empty)));
        Arc::new(Mutex::new(Self {
            name: name.to_owned(),
            program: program(name, "first".into(), setting, &answer, trace),
            answer,
            cut: None,
            reachable: true,
            dials_held: false,
            waiting: Vec::new(),
        }))
    }
}

fn connect_to(host: &Arc<Mutex<Host>>, trace: &Trace) -> Connect {
    let (host, trace) = (Arc::clone(host), trace.clone());
    Arc::new(move || {
        let (host, trace) = (Arc::clone(&host), trace.clone());
        Box::pin(async move {
            let held = {
                let mut host = host.lock().unwrap();
                trace.note("heard", json!({ "host": host.name, "dialed": true }));
                host.dials_held.then(|| {
                    let (let_through, waits) = oneshot::channel();
                    host.waiting.push(let_through);
                    waits
                })
            };
            if let Some(held) = held {
                held.await.unwrap();
            }
            let mut host = host.lock().unwrap();
            if !host.reachable {
                return Err(RemoteError::new("the host is out of reach"));
            }
            let (link_side, host_side, cut) = wire();
            host.cut = Some(cut);
            let program = Arc::clone(&host.program);
            let id = program.with(|endpoint, now| endpoint.attach(host_side.output, now));
            tokio::spawn(run_connection(program, id, host_side.input));
            Ok(link_side)
        })
    })
}

async fn run_connection(
    program: Arc<Program>,
    id: ConnectionId,
    mut input: tokio::sync::mpsc::Receiver<StreamEvent>,
) {
    let every = EndpointLimits::default().tick_interval();
    let mut ticks = interval_at(Instant::now() + every, every);
    while program.with(|endpoint, _| endpoint.holds(id)) {
        tokio::select! {
            event = input.recv() => program.with(|endpoint, _| match event.unwrap() {
                StreamEvent::Data(bytes) => endpoint.receive(id, &bytes),
                StreamEvent::Ended => endpoint.stream_ended(id),
                StreamEvent::Closed => endpoint.stream_closed(id),
                StreamEvent::Failed(message) => endpoint.stream_failed(id, &message),
            }),
            _ = ticks.tick() => program.with(|endpoint, now| endpoint.tick(id, now)),
        }
    }
}

struct FakePort {
    renderer: u64,
    trace: Trace,
    listeners: Mutex<Vec<PortListener>>,
}

impl FakePort {
    fn input(&self, input: &PortInput) {
        for listener in self.listeners.lock().unwrap().iter() {
            listener(input.clone());
        }
    }
}

impl RendererPort for FakePort {
    fn post_message(&self, message: PortMessage) {
        let entry = json!({ "renderer": self.renderer, "message": message });
        self.trace.note("ports", entry);
    }

    fn listen(&self, listener: PortListener) {
        self.listeners.lock().unwrap().push(listener);
    }
}

enum Transport {
    Link(RemoteLink),
    Hub(LinkHub),
}

struct World {
    setting: Setting,
    trace: Trace,
    hosts: IndexMap<String, Arc<Mutex<Host>>>,
    transport: Transport,
    ports: HashMap<u64, Arc<FakePort>>,
}

fn link_facts(output: LinkOutput) -> Value {
    match output {
        LinkOutput::Event(event) => json!({ "event": event }),
        LinkOutput::State { state, detail } => json!({ "state": state.as_str(), "detail": detail }),
        LinkOutput::Gap(gap) => json!({ "gap": {
            "direction": if gap.direction == GapDirection::Incoming { "incoming" } else { "outgoing" },
            "lostFrom": gap.lost_from,
            "lostTo": gap.lost_to,
            "cause": gap.cause.as_str(),
        } }),
        LinkOutput::SessionsLost(lost) => json!({ "lost": lost }),
        LinkOutput::Adoptable(adoptable) => json!({ "adoptable": adoptable }),
        LinkOutput::Snapshot(snapshot) => json!({ "snapshot": snapshot }),
        LinkOutput::Log(line) => json!({ "host": "host", "log": line }),
    }
}

impl World {
    fn new(setting: Setting) -> Self {
        let trace = Trace {
            began: Instant::now(),
            lists: Arc::default(),
        };
        let told = trace.clone();
        let mut hosts = IndexMap::new();
        let transport = if setting.hub {
            let routes = Routes {
                command: command_route,
                request: request_route,
            };
            let listener = move |output| {
                let facts = match output {
                    HubOutput::Event(event) => json!({ "event": event }),
                    HubOutput::SessionEnded(session_id) => json!({ "ended": session_id }),
                    HubOutput::Log { host_id, line } => json!({ "host": host_id, "log": line }),
                };
                told.note("told", facts);
            };
            Transport::Hub(LinkHub::new(routes, Arc::new(listener)))
        } else {
            let host = Host::new("host", &setting, &trace);
            let options = options_for(&host, &setting, &trace);
            hosts.insert("host".to_owned(), host);
            let listener = move |output| told.note("told", link_facts(output));
            Transport::Link(RemoteLink::new(options, Arc::new(listener)))
        };
        Self {
            setting,
            trace,
            hosts,
            transport,
            ports: HashMap::new(),
        }
    }

    fn host(&mut self, name: &str) -> Arc<Mutex<Host>> {
        let host = self
            .hosts
            .entry(name.to_owned())
            .or_insert_with(|| Host::new(name, &self.setting, &self.trace));
        Arc::clone(host)
    }

    fn link(&self, host: &str) -> Option<RemoteLink> {
        match &self.transport {
            Transport::Link(link) => Some(link.clone()),
            Transport::Hub(hub) => hub.link_of(host),
        }
    }

    fn hub(&self) -> &LinkHub {
        match &self.transport {
            Transport::Hub(hub) => hub,
            Transport::Link(_) => unreachable!("the script has a hub"),
        }
    }

    fn watch<T: Send + 'static>(
        &self,
        name: String,
        answer: Awaited<T>,
        write: fn(T) -> Option<Value>,
    ) {
        let trace = self.trace.clone();
        tokio::spawn(async move {
            let mut facts = Map::from_iter([("as".to_owned(), name.into())]);
            match answer.await {
                Ok(result) => {
                    if let Some(result) = write(result) {
                        facts.insert("result".to_owned(), result);
                    }
                }
                Err(error) => {
                    let mut wire = error.to_wire();
                    let mut written = Map::new();
                    for key in ["name", "message", "code", "hostGap", "hostTookRequest"] {
                        if let Some(value) = wire.remove(key) {
                            written.insert(key.to_owned(), value);
                        }
                    }
                    facts.insert("error".to_owned(), written.into());
                }
            }
            trace.note("answers", facts.into());
        });
    }

    fn watch_rejoin(&self, name: String, answer: Awaited<Vec<Rejoined>>) {
        self.watch(name, answer, |rejoined| {
            let outcomes = rejoined.into_iter().map(
                |outcome| json!({ "sessionId": outcome.session_id, "rejoined": outcome.rejoined }),
            );
            Some(outcomes.collect())
        });
    }

    fn run(&mut self, HostStep { host: name, step }: HostStep) {
        let link = |world: &Self| world.link(&name).unwrap();
        match step {
            Step::Start => link(self).start(),
            Step::Stop => link(self).stop(),
            Step::Redial => link(self).redial_now(),
            Step::Shutdown => link(self).shutdown(),
            Step::ShutdownHub => self.hub().shutdown(),
            Step::RemoveHost => self.hub().remove_host(&name),
            Step::AddHost { sessions } => {
                let host = self.host(&name);
                let options = options_for(&host, &self.setting, &self.trace);
                self.hub().add_host(&name, options, &sessions);
            }
            Step::Hold { sessions } => link(self).adopt_sessions(sessions),
            Step::Rejoin { r#as, sessions } => {
                self.watch_rejoin(r#as, link(self).rejoin_sessions(sessions))
            }
            Step::Adopt { r#as, sessions } => {
                self.host(&name);
                self.watch_rejoin(r#as, self.hub().adopt(&name, sessions));
            }
            Step::Post { command } => match &self.transport {
                Transport::Link(link) => link.post(command).unwrap(),
                Transport::Hub(hub) => hub.post(&command).unwrap(),
            },
            Step::Request {
                r#as,
                method,
                params,
                timeout_ms,
            } => {
                let timeout = timeout_ms.map(Duration::from_millis);
                let answer = match &self.transport {
                    Transport::Link(link) => link.request(&method, params, timeout),
                    Transport::Hub(hub) => hub.request(&method, params, timeout),
                };
                self.watch(r#as, answer, |result| result);
            }
            Step::Helper {
                r#as,
                method,
                params,
                raw,
                timeout_ms,
            } => {
                let method = HelperMethod::from_name(&method).unwrap();
                let timeout = timeout_ms.map(Duration::from_millis);
                let raw = Bytes::from(raw.unwrap_or_default());
                let answer = link(self).request_helper_raw(method, params, raw, timeout);
                self.watch(r#as, answer, |result| result);
            }
            Step::Large {
                r#as,
                param_bytes,
                raw_bytes,
            } => {
                let params = json!({ "path": "x".repeat(param_bytes) });
                let raw = Bytes::from(vec![0; raw_bytes]);
                let answer =
                    link(self).request_helper_raw(HelperMethod::WriteFileRaw, params, raw, None);
                self.watch(r#as, answer, |result| result);
            }
            Step::Port { renderer } => {
                let port = Arc::new(FakePort {
                    renderer,
                    trace: self.trace.clone(),
                    listeners: Mutex::default(),
                });
                self.ports.insert(renderer, Arc::clone(&port));
                let port: Arc<dyn RendererPort> = port;
                match &self.transport {
                    Transport::Link(link) => link.attach_renderer_port(renderer, port),
                    Transport::Hub(hub) => hub.attach_renderer_port(renderer, &port),
                }
            }
            Step::ClosePort { renderer } => self.ports[&renderer].input(&PortInput::Closed),
            Step::PortMessage { renderer, message } => {
                self.ports[&renderer].input(&PortInput::Message(message));
            }
            Step::Say { message, text, hex } => {
                let raw = hex.map_or_else(
                    || text.unwrap_or_default().into_bytes(),
                    |hex| bytes_of(&hex),
                );
                let program = Arc::clone(&self.host(&name).lock().unwrap().program);
                program.with(|endpoint, now| endpoint.send(&message, &raw, now).unwrap());
            }
            Step::Snapshot { answer } => {
                *self.host(&name).lock().unwrap().answer.lock().unwrap() = answer;
            }
            Step::Restart { started_at } => {
                let host = self.host(&name);
                let mut host = host.lock().unwrap();
                host.program = program(&name, started_at, &self.setting, &host.answer, &self.trace);
            }
            Step::Drop => {
                let cut = self.host(&name).lock().unwrap().cut.take();
                cut.unwrap().now();
            }
            Step::Reach { reachable } => self.host(&name).lock().unwrap().reachable = reachable,
            Step::HoldDials { held } => {
                let host = self.host(&name);
                let mut host = host.lock().unwrap();
                host.dials_held = held;
                if !held {
                    for let_through in host.waiting.drain(..) {
                        let_through.send(()).unwrap();
                    }
                }
            }
            Step::Owns {
                command,
                method,
                params,
            } => {
                let owns = match command {
                    Some(command) => self.hub().owns_command(&command),
                    None => self.hub().owns_request(&method.unwrap(), &params.unwrap()),
                };
                self.trace.note("answers", json!({ "owns": owns }));
            }
            Step::Look { session } => {
                let facts = json!({
                    "host": self.hub().host_of_session(&session),
                    "livePty": self.hub().has_live_pty(&session),
                });
                self.trace.note("answers", facts);
            }
            Step::Advance { .. } => {}
        }
    }

    fn outcome(&self) -> Value {
        let states: Vec<Option<&str>> = self
            .hosts
            .keys()
            .map(|name| self.link(name).map(|link| link.state().as_str()))
            .collect();
        json!({
            "told": self.trace.list("told"),
            "answers": self.trace.list("answers"),
            "ports": self.trace.list("ports"),
            "heard": self.trace.list("heard"),
            "states": states,
        })
    }
}

fn options_for(host: &Arc<Mutex<Host>>, setting: &Setting, trace: &Trace) -> RemoteLinkOptions {
    let identity = RemoteLinkIdentity {
        install_id: "install-a".to_owned(),
        boot_id: "boot-1".to_owned(),
        label: "a test computer".to_owned(),
    };
    let mut options = RemoteLinkOptions::new(identity, connect_to(host, trace), trace.clock());
    options.reconnect = Reconnect {
        initial_delay: Duration::from_millis(setting.initial_delay_ms.unwrap_or(100)),
        max_delay: Duration::from_millis(setting.max_delay_ms.unwrap_or(400)),
    };
    if let Some(timeout) = setting.request_timeout_ms {
        options.request_timeout = Duration::from_millis(timeout);
    }
    options
}

fn bytes_of(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect()
}

/// Let everything run that this moment brought about.
async fn settle() {
    for _ in 0..200 {
        tokio::task::yield_now().await;
    }
}

async fn run_scripts(recording: &str) {
    for case in load(env!("CARGO_MANIFEST_DIR"), recording) {
        let mut world = World::new(case.argument(0));
        for step in case.argument::<Vec<HostStep>>(1) {
            let ms = match step.step {
                Step::Advance { ms } => ms,
                _ => 1,
            };
            world.run(step);
            settle().await;
            sleep(Duration::from_millis(ms)).await;
            settle().await;
        }
        case.assert_returns(&world.outcome());
    }
}

#[tokio::test(start_paused = true)]
async fn a_link_does_what_the_original_does() {
    run_scripts("link-script").await;
}

#[tokio::test(start_paused = true)]
async fn a_hub_does_what_the_original_does() {
    run_scripts("hub-script").await;
}

/// An agent on a host runs on for good when its session is removed first and the kill after it reaches no host.
#[tokio::test(start_paused = true)]
async fn the_kill_of_a_removed_session_still_goes_to_its_host() {
    run_scripts("newer/hub-script-removed").await;
}

fn setting(json: Value) -> Setting {
    serde_json::from_value(json).unwrap()
}

fn step(world: &mut World, json: Value) {
    world.run(serde_json::from_value(json).unwrap());
}

/// The router calls the hub back from inside its listener, and what that brings has to come after.
#[tokio::test(start_paused = true)]
async fn a_listener_may_call_back_in() {
    let world = World::new(setting(json!({})));
    let options = options_for(&world.hosts["host"], &world.setting, &world.trace);
    let slot: Arc<Mutex<Option<RemoteLink>>> = Arc::default();
    let told: Arc<Mutex<Vec<String>>> = Arc::default();
    let link = RemoteLink::new(options, {
        let (slot, told) = (Arc::clone(&slot), Arc::clone(&told));
        Arc::new(move |output| {
            if let LinkOutput::State { state, .. } = output {
                let link = slot.lock().unwrap().clone().unwrap();
                if state.as_str() == "connected" {
                    link.stop();
                }
                told.lock().unwrap().push(state.as_str().to_owned());
            }
        })
    });
    *slot.lock().unwrap() = Some(link.clone());
    link.start();
    sleep(Duration::from_millis(5)).await;
    assert_eq!(*told.lock().unwrap(), ["connected", "stopped"]);
    slot.lock().unwrap().take();
}

/// As in the original, whose listener runs before the hub forgets the PTY.
#[tokio::test(start_paused = true)]
async fn an_exit_is_heard_while_its_pty_is_still_known() {
    let mut world = World::new(setting(json!({})));
    let slot: Arc<Mutex<Option<LinkHub>>> = Arc::default();
    let heard: Arc<Mutex<Vec<(&str, bool)>>> = Arc::default();
    let routes = Routes {
        command: command_route,
        request: request_route,
    };
    let hub = LinkHub::new(routes, {
        let (slot, heard) = (Arc::clone(&slot), Arc::clone(&heard));
        Arc::new(move |output| {
            let what = match output {
                HubOutput::Event(event) if event.0["type"] == "exit" => "exit",
                HubOutput::SessionEnded(_) => "ended",
                _ => return,
            };
            let hub = slot.lock().unwrap().clone().unwrap();
            heard.lock().unwrap().push((what, hub.has_live_pty("s1")));
        })
    });
    *slot.lock().unwrap() = Some(hub.clone());
    let options = options_for(&world.hosts["host"], &world.setting, &world.trace);
    hub.add_host("host", options, &[]);
    sleep(Duration::from_millis(5)).await;
    let params = json!({ "sessionId": "s1", "ptyId": 1, "hostId": "host" });
    let _started = hub.request("spawn", params, None);
    let exit =
        json!({ "type": "exit", "ptyId": 1, "sessionId": "s1", "exitCode": 0, "signal": null });
    step(
        &mut world,
        json!({ "do": "say", "message": { "t": "event", "event": exit } }),
    );
    sleep(Duration::from_millis(5)).await;
    assert_eq!(*heard.lock().unwrap(), [("exit", true), ("ended", false)]);
    slot.lock().unwrap().take();
}

/// The agent could be running on the host with nobody who knows of it.
#[tokio::test(start_paused = true)]
async fn a_start_nobody_awaits_is_ended_all_the_same() {
    let mut world = World::new(setting(json!({ "hub": true, "requestTimeoutMs": 200 })));
    step(&mut world, json!({ "do": "addHost" }));
    sleep(Duration::from_millis(5)).await;
    let params = json!({ "sessionId": "s1", "ptyId": 41, "hostId": "host" });
    drop(world.hub().request("spawn", params, None));
    assert!(world.hub().has_live_pty("s1"));
    sleep(Duration::from_millis(300)).await;
    let last = world.trace.list("heard").pop().unwrap();
    assert_eq!(
        last["json"]["command"],
        json!({ "type": "kill", "ptyId": 41 })
    );
    assert_eq!(world.hub().host_of_session("s1"), None);
}

#[tokio::test(start_paused = true)]
async fn a_message_that_fits_no_frame_is_refused_and_the_link_goes_on() {
    let mut world = World::new(setting(json!({})));
    step(&mut world, json!({ "do": "port", "renderer": 1 }));
    step(&mut world, json!({ "do": "start" }));
    sleep(Duration::from_millis(5)).await;
    let write = |data: String| json!({ "type": "write", "ptyId": 1, "data": data });
    let link = world.link("host").unwrap();
    let too_large = serde_json::from_value(write("x".repeat(300 * 1024))).unwrap();
    assert!(link.post(too_large).is_err());
    step(
        &mut world,
        json!({ "do": "portMessage", "renderer": 1, "message": write("x".repeat(2 * 1024 * 1024)) }),
    );
    let log = world.trace.list("told").pop().unwrap();
    assert_eq!(
        log["log"],
        "a renderer's message was dropped: a 2097152 byte raw body is over the 1048576 byte limit"
    );
    link.post(serde_json::from_value(write("fits".to_owned())).unwrap())
        .unwrap();
    sleep(Duration::from_millis(5)).await;
    let last = world.trace.list("heard").pop().unwrap();
    assert_eq!(last["json"]["command"], write("fits".to_owned()));
}

/// Starts a link whose one connection brings these, and gives what it told.
async fn told_of(events: Vec<StreamEvent>) -> Vec<Value> {
    let world = World::new(setting(json!({})));
    let mut options = options_for(&world.hosts["host"], &world.setting, &world.trace);
    let connection = Arc::new(Mutex::new(Some(brings(events))));
    options.connect = Arc::new(move || {
        let connection = connection.lock().unwrap().take();
        Box::pin(async move { connection.ok_or_else(|| RemoteError::new("out of reach")) })
    });
    let told: Arc<Mutex<Vec<Value>>> = Arc::default();
    let into = Arc::clone(&told);
    let link = RemoteLink::new(
        options,
        Arc::new(move |output| into.lock().unwrap().push(link_facts(output))),
    );
    link.start();
    sleep(Duration::from_millis(5)).await;
    link.stop();
    let mut told = told.lock().unwrap();
    std::mem::take(&mut *told)
}

/// The settings screen shows why a host was never reached.
#[tokio::test(start_paused = true)]
async fn a_connection_that_ends_before_the_host_answers_says_why() {
    for (event, why) in [
        (StreamEvent::Ended, "the peer ended the connection"),
        (StreamEvent::Closed, "the connection closed"),
        (
            StreamEvent::Failed("no route to the host".to_owned()),
            "the connection failed: no route to the host",
        ),
    ] {
        let told = told_of(vec![event]).await;
        let state = json!({ "state": "connecting", "detail": why });
        assert!(told.contains(&state), "{told:?}");
    }
}

/// A host program that breaks the protocol is a defect, so it is reported as one.
#[tokio::test(start_paused = true)]
async fn a_frame_that_breaks_the_protocol_is_reported() {
    let told = told_of(vec![StreamEvent::Data(oversized_frame())]).await;
    let report = told
        .iter()
        .find(|told| told["event"]["type"] == "handledError")
        .unwrap_or_else(|| panic!("no report in {told:?}"));
    assert_eq!(report["event"]["code"], "remote_frame");
    assert_eq!(report["event"]["error"]["name"], "FrameError");
}

#[tokio::test(start_paused = true)]
async fn a_snapshot_that_cannot_be_read_is_logged_and_no_session_is_lost() {
    let mut world = World::new(setting(json!({})));
    step(&mut world, json!({ "do": "snapshot", "answer": 5 }));
    let link = world.link("host").unwrap();
    link.adopt_sessions([
        serde_json::from_value(json!({ "sessionId": "s1", "ptyId": 1 })).unwrap(),
    ]);
    step(&mut world, json!({ "do": "start" }));
    sleep(Duration::from_millis(5)).await;
    let told = world.trace.list("told");
    let mut logged = told.iter().filter_map(|told| told["log"].as_str());
    let why = "snapshot failed: the host's snapshot cannot be read: ";
    assert!(logged.any(|line| line.starts_with(why)), "{told:?}");
    assert!(
        told.iter().all(|told| told.get("lost").is_none()),
        "{told:?}"
    );
}

/// What a window shows is sent again after each dial. When that fits no frame the link says so, and asks for
/// nothing over a connection the host would not follow.
#[tokio::test(start_paused = true)]
async fn a_focus_too_large_to_send_again_is_reported() {
    let mut world = World::new(setting(json!({})));
    let link = world.link("host").unwrap();
    let focus = json!({
        "type": "setRendererFocus", "rendererId": 1, "sessionIds": ["x".repeat(300 * 1024)],
    });
    assert!(link.post(serde_json::from_value(focus).unwrap()).is_err());
    step(&mut world, json!({ "do": "start" }));
    sleep(Duration::from_millis(5)).await;
    let told = world.trace.list("told");
    assert!(
        told.iter()
            .any(|told| told["event"]["code"] == "remote_handler"),
        "{told:?}"
    );
    let heard = world.trace.list("heard");
    assert!(
        heard
            .iter()
            .all(|heard| heard["json"]["method"] != "snapshot"),
        "{heard:?}"
    );
}

/// The listener can remove the host as its window is wired up, before the link has begun to dial.
#[tokio::test(start_paused = true)]
async fn a_host_that_is_removed_while_it_is_added_is_not_dialed() {
    struct Removes(Mutex<Option<LinkHub>>);
    impl RendererPort for Removes {
        fn post_message(&self, _message: PortMessage) {}
        fn listen(&self, _listener: PortListener) {
            if let Some(hub) = self.0.lock().unwrap().take() {
                hub.remove_host("host");
            }
        }
    }
    let world = World::new(setting(json!({})));
    let routes = Routes {
        command: command_route,
        request: request_route,
    };
    let told: Arc<Mutex<Vec<String>>> = Arc::default();
    let into = Arc::clone(&told);
    let hub = LinkHub::new(
        routes,
        Arc::new(move |output| into.lock().unwrap().push(format!("{output:?}"))),
    );
    let port: Arc<dyn RendererPort> = Arc::new(Removes(Mutex::new(Some(hub.clone()))));
    hub.attach_renderer_port(1, &port);
    let options = options_for(&world.hosts["host"], &world.setting, &world.trace);
    let link = hub.add_host("host", options, &[]);
    sleep(Duration::from_millis(500)).await;
    assert_eq!(link.state().as_str(), "stopped");
    // A link that outlives its hub is told of to nobody.
    drop(port);
    drop(hub);
    let told_before = told.lock().unwrap().len();
    link.start();
    sleep(Duration::from_millis(5)).await;
    assert_eq!(told.lock().unwrap().len(), told_before);
    link.stop();
}
