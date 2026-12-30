//! The program on the host: it holds the terminals, whoever is connected, and answers the link.
//!
//! The terminals belong to a pty host core of its own, the same one the app uses for its local terminals. The
//! server puts a ledger beside it: which session and task each terminal is for, which id the link knows it by,
//! and whether it still runs. A link that was away, or an app that was restarted, reads the ledger to rebuild
//! what it missed.
//!
//! One app owns the host at a time. Another one is refused while the owner is connected or a terminal runs.
//!
//! [`State`] has no input or output. [`HelperServer`] holds it under a lock and hands out what it brings, in
//! order and with no lock held. A request does all that has to follow the order of the messages before the
//! next message is read, and only the rest of it runs beside them.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use bytes::Bytes;
use indexmap::{IndexMap, IndexSet};
use kangentic_shared_domain::remote::host_held_sentence;
use kangentic_shared_domain::utils::{is_fish_shell, is_nushell_shell};
use kangentic_shared_types::ExitSequenceStep;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use tokio::time::sleep;

use super::EventSink;
use super::file_tail::{FileTail, FileTailLimits, HeldSizes, StreamRange};
use super::home_files::Home;
use super::hook_watcher::{HookWatcher, HookWatcherLimits};
use super::host_command::{HostCommandOptions, run_host_command};
use super::host_files::{HostFiles, on_disk};
use super::json_patch::JsonFilePatcher;
use super::listening_ports::read_listening_ports;
use super::program_versions::{list_installed_versions, prune_old_versions};
use crate::connection::{
    Clock, Connection, ConnectionOwner, Outbox, StreamEvent, drive, feed, iso_time,
};
use crate::error::RemoteError;
use crate::host_path::{base_name, folder_of, resolve};
use crate::json::{js_string, text_of};
use crate::link::remote_link::Answer;
use crate::link::{PortInput, PortListener, RendererPort};
use crate::process::ProgramStarter;
use crate::protocol::frame_codec::FrameTooLargeError;
use crate::protocol::host_reply_too_large::host_reply_too_large_error;
use crate::protocol::message_parts::{
    JOINS_PARTS_IDENTITY_KEY, MAX_SPLIT_MESSAGE_BYTES, MESSAGE_PART_BYTES, packed_message_bytes,
    split_message,
};
use crate::protocol::messages::{
    HOST_LOGIN_SHELL, HelperMethod, HelperSessionRecord, HelperSnapshot, HelperToLinkMessage,
    HostCommandRequest, HostFileWrite, HostInfo, HostProgramInfo, JsonPatchRequest,
    LinkToHelperMessage, ListeningPortsResult, PathsParams, PortMessage, PruneVersionsParams,
    PruneVersionsResult, PtyCommand, PtyEvent, ReadFileParams, RebindParams, RebindResult,
    RemoveFilesParams, ReplyOutcome, RetireIfIdleParams, RetireIfIdleResult,
    SPAWN_REFUSED_LIVE_CODE, SPAWN_REFUSED_RETIRING_CODE, SessionParams, SuspendAllParams,
    SuspendAllResult, WatchFilesParams, WatchFilesResult, WatchHooksParams, WatchingResult,
    WriteFileRawParams, WriteFilesParams, count, join_port_message, split_port_message,
};
use crate::protocol::resume_endpoint::{
    ConnectionId, EndpointLimits, EndpointOptions, Event, GapCause, GapDirection, GapInfo,
    PeerHello, ProtocolRange, ResumeEndpoint, Role,
};
use crate::{Later, Millis, lock, timer_delay};

/// The one renderer the core knows: the link, which splits the output over the app's windows itself.
const LINK_RENDERER_ID: u64 = 1;
pub const HELPER_PROTOCOL: ProtocolRange = ProtocolRange { min: 1, max: 1 };
/// What the ssh session that started this program set, which no terminal should see.
const SESSION_ENV_PREFIX: &str = "SSH_";
const SESSION_ENV_NAMES: [&str; 3] = ["NODE_OPTIONS", "NODE_PATH", "_"];
/// The file tail waits while the link is this far behind, so a long transcript never holds up a terminal.
pub const TAIL_ROOM_BYTES: usize = 256 * 1024;
/// Lets the answer reach the app before the program ends.
const RETIRE_EXIT_DELAY: Duration = Duration::from_millis(250);
/// How long an agent has to end by itself after its last key.
const EXIT_GRACE_MS: f64 = 1500.0;

/// The pty host core that runs this host's terminals.
///
/// It may call its event callback, and a port it was given, on any thread, also from inside these calls. It
/// holds none of its own locks as it does, because either can lead straight back into one of these.
pub trait PtyCore: Send + Sync {
    fn handle_command(&self, command: PtyCommand);

    /// Answer a request of the pty host's own. What has to follow the order of the calls happens in this call,
    /// and only the rest of it when the answer is awaited.
    fn handle_request(&self, method: &str, params: Value) -> Later<Answer>;

    /// Send this renderer's terminal output to the port, in place of any earlier one it had.
    ///
    /// The server closes the port itself, and then sends `forgetRenderer`. A closed port takes nothing.
    fn attach_renderer_port(&self, renderer_id: u64, port: Arc<dyn RendererPort>);

    /// The sessions whose terminal shows its alternate screen.
    fn sessions_in_alt_screen(&self) -> HashSet<String>;
}

/// Takes the core's events.
pub type CoreEvents = Arc<dyn Fn(PtyEvent) + Send + Sync>;

/// `writeExitSteps`: types the texts of an agent's exit sequence, with its pauses between them. The first text
/// is typed in the call.
pub type WriteExitSteps =
    Arc<dyn Fn(Box<dyn Fn(&str) + Send + Sync>, Vec<ExitSequenceStep>) + Send + Sync>;

#[derive(Clone)]
pub struct HelperServerOptions {
    /// The user's home folder. Nothing outside it is read or written for the app.
    pub home_directory: String,
    /// This program's own environment.
    pub base_env: IndexMap<String, String>,
    pub proc_directory: String,
    /// The version folder this program runs from, or `None` for one that is no install.
    pub program_directory: Option<String>,
    pub process_id: u32,
    pub endpoint: EndpointLimits,
    pub max_split_message_bytes: usize,
    pub clock: Clock,
    pub files: Arc<dyn HostFiles>,
    pub programs: Arc<dyn ProgramStarter>,
    pub write_exit_steps: WriteExitSteps,
    /// `FISH_START_ARGS`
    pub fish_start_args: Vec<String>,
    pub log: Arc<dyn Fn(&str) + Send + Sync>,
    /// Ends this program, once the app asked and no terminal runs.
    pub retire: Arc<dyn Fn() + Send + Sync>,
}

/// What a helper has to be given. The rest has a default.
pub struct HelperOutside {
    pub files: Arc<dyn HostFiles>,
    pub programs: Arc<dyn ProgramStarter>,
    pub write_exit_steps: WriteExitSteps,
    pub fish_start_args: Vec<String>,
}

impl HelperServerOptions {
    #[must_use]
    pub fn new(
        home_directory: impl Into<String>,
        base_env: IndexMap<String, String>,
        process_id: u32,
        clock: Clock,
        outside: HelperOutside,
    ) -> Self {
        Self {
            home_directory: home_directory.into(),
            base_env,
            proc_directory: "/proc".to_owned(),
            program_directory: None,
            process_id,
            endpoint: EndpointLimits::default(),
            max_split_message_bytes: MAX_SPLIT_MESSAGE_BYTES,
            clock,
            files: outside.files,
            programs: outside.programs,
            write_exit_steps: outside.write_exit_steps,
            fish_start_args: outside.fish_start_args,
            log: Arc::new(|_| {}),
            retire: Arc::new(|| {}),
        }
    }
}

fn read<T: DeserializeOwned>(params: Value) -> Result<T, RemoteError> {
    serde_json::from_value(params).map_err(|error| {
        RemoteError::named(
            "TypeError",
            format!("the request's parameters cannot be read: {error}"),
        )
    })
}

fn answer_with(result: impl Serialize) -> Answer {
    serde_json::to_value(result)
        .map(Some)
        .map_err(|error| RemoteError::new(error.to_string()))
}

/// The host's environment as a terminal or a command gets it.
fn without_ssh_session(env: &IndexMap<String, String>) -> IndexMap<String, String> {
    env.iter()
        .filter(|(name, _)| {
            !name.starts_with(SESSION_ENV_PREFIX) && !SESSION_ENV_NAMES.contains(&name.as_str())
        })
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

fn host_info(home: &str, env: &IndexMap<String, String>) -> HostInfo {
    let shell_path = env
        .get("SHELL")
        .filter(|shell| !shell.is_empty())
        .map_or("/bin/sh", String::as_str);
    HostInfo {
        home: home.to_owned(),
        shell_path: shell_path.to_owned(),
        shell_name: base_name(shell_path).to_lowercase(),
    }
}

fn login_shell_args(shell_name: &str, fish_start_args: &[String]) -> Vec<String> {
    if is_fish_shell(shell_name) {
        return fish_start_args.to_vec();
    }
    if is_nushell_shell(shell_name) {
        return Vec::new();
    }
    let flag = if matches!(shell_name, "bash" | "zsh") {
        "--login"
    } else {
        "-l"
    };
    vec![flag.to_owned()]
}

/// A terminal this program holds, or held until it ended.
struct LedgerEntry {
    task_id: Option<String>,
    project_id: String,
    core_pty_id: u64,
    pid: i64,
    /// Shared with the timer that ends it at quit, which outlives the entry.
    alive: Arc<AtomicBool>,
    exit_code: Option<i64>,
    exit_sequence: Vec<ExitSequenceStep>,
    /// The app let go of the session while it still ran, so the entry goes with its exit.
    removed: bool,
}

impl LedgerEntry {
    fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Acquire)
    }
}

/// A terminal the core was asked for and has not answered yet.
struct PendingSpawn {
    session_id: String,
    task_id: Option<String>,
    /// It was killed before it started.
    ended: bool,
    /// What the core said of it before its answer. The app hears it after the answer, as it does in the
    /// original, where nothing comes between the two.
    held: Vec<PtyEvent>,
}

impl PendingSpawn {
    fn is_told_of_by(&self, core_pty_id: u64, event: &PtyEvent) -> bool {
        match event.get("ptyId") {
            Some(pty_id) => count(pty_id) == Some(core_pty_id),
            None => event.text("sessionId") == Some(&self.session_id),
        }
    }
}

/// A request the link waits for.
#[derive(Clone)]
struct Asked {
    /// Which start of the app asked. An answer to an earlier one goes to nobody.
    app_start: u64,
    id: u64,
    method: String,
}

/// What to do with what the core answers.
enum AfterCore {
    Answer(Asked),
    Spawn { asked: Asked, spawn: Box<Spawn> },
    Scrollback { asked: Asked, request_id: u64 },
}

/// What the ledger needs of a spawn.
struct Spawn {
    wire_pty_id: u64,
    session_id: String,
    entry: LedgerEntry,
}

/// What follows the last look at a session's hooks.
enum AfterHooks {
    Answer(Asked),
    /// The session's exit, which the app hears after the hooks that came before it.
    Exit(PtyEvent),
}

/// What leaves the state, in order.
enum Effect {
    Log(String),
    Command(PtyCommand),
    AttachPort(Arc<FramedPort>),
    Deliver(Arc<FramedPort>, PortMessage),
    HoldHooks(bool),
    ResendHooks,
    WatchHooks(WatchHooksParams),
    UnwatchHooks {
        session_id: String,
        was_watched: bool,
        after: AfterHooks,
    },
    DetachFiles,
    ResumeFiles(Option<StreamRange>),
    AskCore {
        method: String,
        params: Value,
        after: AfterCore,
    },
    /// A request that needs nothing of the state, or not before its answer.
    Run {
        asked: Asked,
        method: HelperMethod,
        params: Value,
        raw: Bytes,
    },
    /// The snapshot as the request found it, without what only the core knows.
    Snapshot {
        asked: Asked,
        snapshot: HelperSnapshot,
    },
    ProgramInfo {
        asked: Asked,
        live_sessions: u64,
    },
    /// Type an agent's exit sequence, and end it when that did not.
    TypeExit {
        core_pty_id: u64,
        steps: Vec<ExitSequenceStep>,
        alive: Arc<AtomicBool>,
    },
    Retire,
}

struct Owner {
    install_id: String,
    boot_id: String,
    label: String,
}

struct State {
    own: Weak<Shared>,
    endpoint: ResumeEndpoint,
    home: Arc<Home>,
    host: HostInfo,
    spawn_env: IndexMap<String, String>,
    fish_start_args: Vec<String>,
    process_id: u32,
    max_split_message_bytes: usize,
    started_at: String,
    ledger: IndexMap<String, LedgerEntry>,
    wire_to_core: HashMap<u64, u64>,
    core_to_wire: HashMap<u64, u64>,
    /// The terminals the core was asked for, by the core's id.
    starting: IndexMap<u64, PendingSpawn>,
    /// The start an id of the app stands for, as the original keeps it. Of two under way with one id only the
    /// newer is found, and neither once the first of them is answered.
    pending_spawns: IndexMap<u64, u64>,
    next_core_pty_id: u64,
    owner: Option<Owner>,
    owner_epoch: u64,
    /// The start of the app that was connected last.
    detached_from: Option<String>,
    /// What the owner never got of this side's stream, until it is back.
    lost_range: Option<StreamRange>,
    app_start: u64,
    running: IndexSet<u64>,
    port: Option<Arc<FramedPort>>,
    link_joins_parts: bool,
    next_split_id: u64,
    retiring: bool,
    /// The sessions whose hooks are watched.
    hook_watches: HashSet<String>,
    /// Replays that fitted no message, by the request that asked for them.
    failed_scrollbacks: HashMap<u64, RemoteError>,
    /// Answers that are ready. They go out once the input that brought them is done, as a promise's `then` does.
    settled: VecDeque<(Asked, Answer)>,
    effects: Vec<Effect>,
}

impl State {
    fn new(own: Weak<Shared>, options: &HelperServerOptions, home: Arc<Home>) -> Self {
        let started_at = iso_time(&options.clock);
        Self {
            own,
            endpoint: ResumeEndpoint::new(EndpointOptions {
                role: Role::Helper,
                protocol: HELPER_PROTOCOL,
                identity: Map::from_iter([("startedAt".to_owned(), started_at.as_str().into())]),
                vets_peers: true,
                limits: options.endpoint,
            }),
            host: host_info(home.folder(), &options.base_env),
            home,
            spawn_env: without_ssh_session(&options.base_env),
            fish_start_args: options.fish_start_args.clone(),
            process_id: options.process_id,
            max_split_message_bytes: options.max_split_message_bytes,
            started_at,
            ledger: IndexMap::new(),
            wire_to_core: HashMap::new(),
            core_to_wire: HashMap::new(),
            starting: IndexMap::new(),
            pending_spawns: IndexMap::new(),
            next_core_pty_id: 1,
            owner: None,
            owner_epoch: 0,
            detached_from: None,
            lost_range: None,
            app_start: 0,
            running: IndexSet::new(),
            port: None,
            link_joins_parts: false,
            next_split_id: 1,
            retiring: false,
            hook_watches: HashSet::new(),
            failed_scrollbacks: HashMap::new(),
            settled: VecDeque::new(),
            effects: Vec::new(),
        }
    }

    fn log(&mut self, line: impl Into<String>) {
        self.effects.push(Effect::Log(line.into()));
    }

    fn command(&mut self, command: Value) {
        if let Value::Object(command) = command {
            self.effects.push(Effect::Command(PtyCommand(command)));
        }
    }

    fn live_ledger_count(&self) -> usize {
        self.ledger
            .values()
            .filter(|entry| entry.is_alive())
            .count()
    }

    /// The starts the app's ids lead to, and that were not ended.
    fn pending(&self) -> impl Iterator<Item = &PendingSpawn> {
        let found = self.pending_spawns.values();
        found
            .filter_map(|core_pty_id| self.starting.get(core_pty_id))
            .filter(|pending| !pending.ended)
    }

    /// The terminals that run or are starting.
    fn live_sessions(&self) -> u64 {
        (self.live_ledger_count() + self.pending().count()) as u64
    }

    /// Take everything an input brought about.
    fn finish(&mut self, now: Millis) {
        loop {
            self.take_events(now);
            let Some((asked, answer)) = self.settled.pop_front() else {
                return;
            };
            self.answer(&asked, answer, now);
        }
    }

    fn take_events(&mut self, now: Millis) {
        while let Some(event) = self.endpoint.next_event(now) {
            match event {
                Event::Message { json, raw } => {
                    self.on_link_message(json.unwrap_or_default(), &raw)
                }
                Event::Vet(peer) => {
                    let refusal = self.vet_peer(&peer);
                    self.endpoint.answer_vet(refusal, now);
                }
                Event::Attached { .. } => self.on_attached(),
                Event::Detached { reason, was_active } => self.on_detached(&reason, was_active),
                Event::Gap(gap) => self.on_gap(gap),
                // The reason of the connection's end says it too.
                Event::ProtocolFault(_) => {}
            }
        }
    }

    fn vet_peer(&mut self, peer: &PeerHello) -> Option<String> {
        if peer.role != Role::Link {
            return Some("This helper only talks to a Kangentic link.".to_owned());
        }
        let said = |key: &str| text_of(peer.identity.get(key));
        let Some(install_id) = said("installId").filter(|install_id| !install_id.is_empty()) else {
            return Some("The link did not say which Kangentic installation it is.".to_owned());
        };
        if let Some(owner) = &self.owner
            && owner.install_id != install_id
            && (self.endpoint.connected() || self.live_ledger_count() > 0)
        {
            return Some(host_held_sentence(&owner.label));
        }
        let owner = Owner {
            install_id,
            boot_id: said("bootId").unwrap_or_default(),
            label: said("label").unwrap_or_else(|| "another computer".to_owned()),
        };
        if self
            .owner
            .as_ref()
            .is_some_and(|before| before.boot_id != owner.boot_id)
        {
            self.begin_new_app();
        }
        self.owner = Some(owner);
        self.link_joins_parts = peer
            .identity
            .get(JOINS_PARTS_IDENTITY_KEY)
            .and_then(Value::as_f64)
            == Some(1.0);
        None
    }

    /// The app is another start of it, which knows none of the ids the last one gave.
    fn begin_new_app(&mut self) {
        self.wire_to_core.clear();
        self.core_to_wire.clear();
        self.running.clear();
        self.app_start += 1;
        self.endpoint.begin_new_stream();
        self.effects.push(Effect::ResendHooks);
    }

    fn on_gap(&mut self, gap: GapInfo) {
        let direction = match gap.direction {
            GapDirection::Incoming => "incoming",
            GapDirection::Outgoing => "outgoing",
        };
        self.log(format!(
            "gap {direction} {} {} to {}",
            gap.cause.as_str(),
            gap.lost_from,
            gap.lost_to
        ));
        if gap.direction != GapDirection::Outgoing {
            return;
        }
        let lost = match gap.cause {
            GapCause::Retention => StreamRange {
                from: gap.lost_from,
                to: gap.lost_to,
            },
            GapCause::PeerAhead => StreamRange {
                from: 0,
                to: gap.lost_from,
            },
        };
        self.lost_range = Some(match self.lost_range {
            Some(before) => StreamRange {
                from: before.from.min(lost.from),
                to: before.to.max(lost.to),
            },
            None => lost,
        });
    }

    fn on_attached(&mut self) {
        self.owner_epoch += 1;
        let port = Arc::new(FramedPort {
            server: self.own.clone(),
            closed: AtomicBool::new(false),
            listener: OnceLock::new(),
        });
        self.port = Some(Arc::clone(&port));
        self.effects.push(Effect::AttachPort(port));
        self.effects.push(Effect::HoldHooks(false));
        let lost = self.lost_range.take();
        let boot_id = self.owner.as_ref().map(|owner| &owner.boot_id);
        if boot_id.is_some() && boot_id == self.detached_from.as_ref() {
            self.effects.push(Effect::ResumeFiles(lost));
            if lost.is_some() {
                self.effects.push(Effect::ResendHooks);
            }
        }
        self.log(format!("link attached, owner epoch {}", self.owner_epoch));
    }

    fn on_detached(&mut self, reason: &str, was_active: bool) {
        self.log(format!("connection ended: {reason}"));
        if !was_active {
            return;
        }
        self.effects.push(Effect::HoldHooks(true));
        self.effects.push(Effect::DetachFiles);
        self.detached_from = self.owner.as_ref().map(|owner| owner.boot_id.clone());
        if let Some(port) = self.port.take() {
            port.closed.store(true, Ordering::Release);
        }
        self.command(json!({ "type": "forgetRenderer", "rendererId": LINK_RENDERER_ID }));
        let sessions: Vec<&String> = self.ledger.keys().collect();
        self.command(json!({ "type": "releaseBackpressure", "sessionIds": sessions }));
    }

    /// Send a message, in parts when it fits no frame. `label` is a fixed word that names it in the error.
    fn send(
        &mut self,
        message: HelperToLinkMessage,
        raw: &[u8],
        label: &str,
        now: Millis,
    ) -> Result<(), RemoteError> {
        let json = message.into_json();
        let Err(error) = self.endpoint.send(&json, raw, now) else {
            return Ok(());
        };
        let byte_count = packed_message_bytes(error.json_bytes, error.raw_bytes);
        if !self.link_joins_parts || byte_count > self.max_split_message_bytes {
            let cause = RemoteError::named(FrameTooLargeError::NAME, error.to_string());
            return Err(host_reply_too_large_error(label, byte_count as u64).with_cause(cause));
        }
        let split_id = self.next_split_id;
        self.next_split_id += 1;
        for part in split_message(split_id, &json, raw, MESSAGE_PART_BYTES) {
            self.send_whole(HelperToLinkMessage::Part(part.header), &part.raw, now);
        }
        Ok(())
    }

    /// Send a message that has to fit one frame.
    fn send_whole(&mut self, message: HelperToLinkMessage, raw: &[u8], now: Millis) {
        if let Err(error) = self.endpoint.send(&message.into_json(), raw, now) {
            self.log(format!(
                "a handler threw: {}: {error}",
                FrameTooLargeError::NAME
            ));
        }
    }

    fn send_port(&mut self, message: PortMessage, now: Millis) {
        let label = message.kind().to_owned();
        let (body, raw) = split_port_message(message);
        let request_id = body.count("requestId");
        let sent = self.send(
            HelperToLinkMessage::Port(body),
            &raw.unwrap_or_default(),
            &label,
            now,
        );
        let Err(error) = sent else { return };
        match request_id {
            // In the original the core's own request fails with this error.
            Some(request_id) if label == "scrollback" => {
                self.failed_scrollbacks.insert(request_id, error);
            }
            _ => self.log(format!("a handler threw: {}", error.describe())),
        }
    }

    fn take_core_event(&mut self, event: PtyEvent, now: Millis) {
        if let Some((_, pending)) = self
            .starting
            .iter_mut()
            .find(|(core_pty_id, pending)| pending.is_told_of_by(**core_pty_id, &event))
        {
            pending.held.push(event);
            return;
        }
        if event.kind() == "exit"
            && let Some(session_id) = event.text("sessionId").map(str::to_owned)
        {
            self.note_exit(&session_id, &event);
            if self.hook_watches.contains(&session_id) {
                self.effects.push(Effect::UnwatchHooks {
                    session_id,
                    was_watched: true,
                    after: AfterHooks::Exit(event),
                });
                return;
            }
        }
        self.deliver_core_event(event, now);
    }

    fn note_exit(&mut self, session_id: &str, event: &PtyEvent) {
        let Some(entry) = self.ledger.get_mut(session_id) else {
            return;
        };
        if event.count("ptyId") != Some(entry.core_pty_id) {
            return;
        }
        entry.alive.store(false, Ordering::Release);
        entry.exit_code = event.get("exitCode").and_then(Value::as_i64);
        if entry.removed {
            self.ledger.shift_remove(session_id);
        }
    }

    fn deliver_core_event(&mut self, event: PtyEvent, now: Millis) {
        let event = match event.get("ptyId") {
            Some(pty_id) => {
                let wire_pty_id = count(pty_id).and_then(|pty_id| self.core_to_wire.get(&pty_id));
                let Some(wire_pty_id) = wire_pty_id.copied() else {
                    return;
                };
                event.with("ptyId", wire_pty_id)
            }
            None => event,
        };
        self.send_whole(HelperToLinkMessage::Event(event), &[], now);
    }

    fn on_link_message(&mut self, json: Value, raw: &Bytes) {
        match LinkToHelperMessage::parse(json) {
            Some(LinkToHelperMessage::Command(command)) => self.take_command(command),
            Some(LinkToHelperMessage::Request { id, method, params }) => {
                self.running.insert(id);
                let asked = Asked {
                    app_start: self.app_start,
                    id,
                    method,
                };
                self.run_request(asked, params, raw);
            }
            Some(LinkToHelperMessage::Port(message)) => {
                if let Some(port) = &self.port {
                    let message = join_port_message(message, raw);
                    self.effects
                        .push(Effect::Deliver(Arc::clone(port), message));
                }
            }
            None => {}
        }
    }

    fn take_command(&mut self, command: PtyCommand) {
        if let Some(wire_pty_id) = command.get("ptyId") {
            let Some(wire_pty_id) = count(wire_pty_id) else {
                return;
            };
            if let Some(core_pty_id) = self.wire_to_core.get(&wire_pty_id) {
                let command = command.with("ptyId", *core_pty_id);
                self.effects.push(Effect::Command(command));
            } else if command.kind() == "kill"
                && let Some(core_pty_id) = self.pending_spawns.get(&wire_pty_id)
                && let Some(pending) = self.starting.get_mut(core_pty_id)
            {
                pending.ended = true;
            }
            return;
        }
        if command.kind() == "removeSession"
            && let Some(session_id) = command.text("sessionId")
        {
            match self.ledger.get_mut(session_id) {
                Some(entry) if entry.is_alive() => entry.removed = true,
                _ => drop(self.ledger.shift_remove(session_id)),
            }
        }
        self.effects.push(Effect::Command(command));
    }

    /// Send a request's answer, unless the app that asked is gone.
    fn answer(&mut self, asked: &Asked, answer: Answer, now: Millis) {
        if asked.app_start != self.app_start {
            return;
        }
        let id = asked.id;
        let sent = match answer {
            Ok(Some(Value::String(text))) if self.link_joins_parts => {
                let reply = HelperToLinkMessage::Reply {
                    id,
                    outcome: ReplyOutcome::RawResult,
                };
                self.send(reply, text.as_bytes(), &asked.method, now)
            }
            Ok(result) => {
                let reply = HelperToLinkMessage::Reply {
                    id,
                    outcome: ReplyOutcome::Result(result),
                };
                self.send(reply, &[], &asked.method, now)
            }
            Err(error) => Err(error),
        };
        if let Err(error) = sent {
            let reply = HelperToLinkMessage::Reply {
                id,
                outcome: ReplyOutcome::Failed(error),
            };
            self.send_whole(reply, &[], now);
        }
        self.running.shift_remove(&id);
    }

    /// Do what of a request has to follow the order of the messages.
    fn run_request(&mut self, asked: Asked, params: Value, raw: &Bytes) {
        let method = asked.method.clone();
        let answer = match (method.as_str(), HelperMethod::from_name(&method)) {
            ("spawn", _) => match self.start_spawn(&asked, params) {
                Ok(None) => return,
                Ok(refusal) => Ok(refusal),
                Err(error) => Err(error),
            },
            ("drainWrites", _) => {
                let wire_pty_id = params.get("ptyId");
                let core_pty_id = wire_pty_id
                    .and_then(count)
                    .and_then(|wire| self.wire_to_core.get(&wire));
                match core_pty_id {
                    Some(core_pty_id) => {
                        let params = json!({ "ptyId": core_pty_id });
                        self.ask_core(method, params, AfterCore::Answer(asked));
                        return;
                    }
                    None => Err(RemoteError::new(format!(
                        "no PTY is bound to wire id {}",
                        wire_pty_id.map_or_else(|| "undefined".to_owned(), js_string)
                    ))),
                }
            }
            (_, Some(HelperMethod::Rebind)) => read(params).and_then(|params| self.rebind(&params)),
            (_, Some(HelperMethod::SuspendAll)) => {
                read(params).and_then(|params| self.suspend_all(&params))
            }
            (_, Some(HelperMethod::RetireIfIdle)) => {
                read(params).and_then(|params| self.retire_if_idle(params))
            }
            (_, Some(HelperMethod::WatchHooks)) => {
                read(params).and_then(|params: WatchHooksParams| self.watch_hooks(params))
            }
            (_, Some(HelperMethod::UnwatchHooks)) => match read::<SessionParams>(params) {
                Ok(SessionParams { session_id }) => {
                    self.effects.push(Effect::UnwatchHooks {
                        was_watched: self.hook_watches.contains(&session_id),
                        session_id,
                        after: AfterHooks::Answer(asked),
                    });
                    return;
                }
                Err(error) => Err(error),
            },
            (_, Some(HelperMethod::HostInfo)) => answer_with(&self.host),
            (_, Some(HelperMethod::Snapshot)) => {
                let snapshot = self.snapshot(&HashSet::new());
                self.effects.push(Effect::Snapshot { asked, snapshot });
                return;
            }
            (_, Some(HelperMethod::ProgramInfo)) => {
                let live_sessions = self.live_sessions();
                self.effects.push(Effect::ProgramInfo {
                    asked,
                    live_sessions,
                });
                return;
            }
            (_, Some(method)) => {
                self.effects.push(Effect::Run {
                    asked,
                    method,
                    params,
                    raw: raw.clone(),
                });
                return;
            }
            ("getScrollbackForRenderer", None) => {
                let after = match params.get("requestId").and_then(count) {
                    Some(request_id) => AfterCore::Scrollback { asked, request_id },
                    None => AfterCore::Answer(asked),
                };
                self.ask_core(method, params, after);
                return;
            }
            (_, None) => {
                self.ask_core(method, params, AfterCore::Answer(asked));
                return;
            }
        };
        self.settled.push_back((asked, answer));
    }

    fn ask_core(&mut self, method: String, params: Value, after: AfterCore) {
        self.effects.push(Effect::AskCore {
            method,
            params,
            after,
        });
    }

    /// Ask the core for a terminal, or give the refusal.
    fn start_spawn(&mut self, asked: &Asked, params: Value) -> Answer {
        if self.retiring {
            return Ok(Some(refused(
                "refused: this program is exiting so the app can start its own version",
                SPAWN_REFUSED_RETIRING_CODE,
            )));
        }
        let params: Map<String, Value> = read(params)?;
        let text = |key: &str| params.get(key).and_then(Value::as_str).map(str::to_owned);
        let session_id = text("sessionId").unwrap_or_default();
        let task_id = text("taskId");
        if let Some(task_id) = task_id.as_deref().filter(|task_id| !task_id.is_empty())
            && let Some(message) = self.second_agent_refusal(&session_id, task_id)
        {
            return Ok(Some(refused(&message, SPAWN_REFUSED_LIVE_CODE)));
        }
        let wire_pty_id = params
            .get("ptyId")
            .and_then(count)
            .ok_or_else(|| RemoteError::named("TypeError", "the spawn names no PTY"))?;
        let core_pty_id = self.next_core_pty_id;
        self.next_core_pty_id += 1;
        self.pending_spawns.insert(wire_pty_id, core_pty_id);
        self.starting.insert(
            core_pty_id,
            PendingSpawn {
                session_id: session_id.clone(),
                task_id: task_id.clone(),
                ended: false,
                held: Vec::new(),
            },
        );
        let exit_sequence = params
            .get("exitSequence")
            .and_then(|steps| serde_json::from_value(steps.clone()).ok())
            .unwrap_or_default();
        let entry = LedgerEntry {
            task_id,
            project_id: text("projectId").unwrap_or_default(),
            core_pty_id,
            pid: 0,
            alive: Arc::new(AtomicBool::new(true)),
            exit_code: None,
            exit_sequence,
            removed: false,
        };
        let spawn = Box::new(Spawn {
            wire_pty_id,
            session_id,
            entry,
        });
        let params = self.prepare_spawn(params, core_pty_id);
        let after = AfterCore::Spawn {
            asked: asked.clone(),
            spawn,
        };
        self.ask_core(asked.method.clone(), params, after);
        Ok(None)
    }

    /// Why a task may not get another terminal: one session's agent and another's would both work in its folder.
    fn second_agent_refusal(&self, session_id: &str, task_id: &str) -> Option<String> {
        let live = self.ledger.iter().find(|(other, entry)| {
            entry.is_alive() && entry.task_id.as_deref() == Some(task_id) && *other != session_id
        });
        if let Some((_, live)) = live {
            return Some(format!(
                "refused: task {task_id} already has a live PTY here (pid {})",
                live.pid
            ));
        }
        self.pending()
            .any(|pending| {
                pending.task_id.as_deref() == Some(task_id) && pending.session_id != session_id
            })
            .then(|| format!("refused: task {task_id} already has a PTY starting here"))
    }

    /// The spawn as this host runs it: its own login shell when the app asked for that, and its own environment
    /// with the app's on top.
    fn prepare_spawn(&self, mut params: Map<String, Value>, core_pty_id: u64) -> Value {
        let is_login_shell = params.get("file").and_then(Value::as_str) == Some(HOST_LOGIN_SHELL);
        let given_args = params
            .get("args")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut args: Vec<Value> = Vec::new();
        if is_login_shell {
            params.insert("file".to_owned(), self.host.shell_path.as_str().into());
            let shell_args = login_shell_args(&self.host.shell_name, &self.fish_start_args);
            args.extend(shell_args.into_iter().map(Value::from));
        }
        args.extend(given_args);
        params.insert("args".to_owned(), args.into());
        let mut env: Map<String, Value> = self
            .spawn_env
            .iter()
            .map(|(name, value)| (name.clone(), value.as_str().into()))
            .collect();
        if let Some(Value::Object(own)) = params.get("env") {
            env.extend(own.clone());
        }
        params.insert("env".to_owned(), env.into());
        params.insert("ptyId".to_owned(), core_pty_id.into());
        params.into()
    }

    /// The core answered a spawn.
    fn finish_spawn(&mut self, asked: &Asked, spawn: Spawn, answer: Answer, now: Millis) {
        self.pending_spawns.shift_remove(&spawn.wire_pty_id);
        let pending = self.starting.shift_remove(&spawn.entry.core_pty_id);
        let (ended, held) =
            pending.map_or_else(Default::default, |pending| (pending.ended, pending.held));
        let started = match &answer {
            Ok(Some(result)) if result.get("ok") == Some(&Value::Bool(true)) => Some(result),
            _ => None,
        };
        if let Some(result) = started {
            let core_pty_id = spawn.entry.core_pty_id;
            if ended {
                self.command(json!({ "type": "kill", "ptyId": core_pty_id }));
            } else {
                let pid = result
                    .get("pid")
                    .and_then(Value::as_i64)
                    .unwrap_or_default();
                // As in the original, also when another start of the app took over meanwhile, whose id this is not.
                self.wire_to_core.insert(spawn.wire_pty_id, core_pty_id);
                self.core_to_wire.insert(core_pty_id, spawn.wire_pty_id);
                self.ledger
                    .insert(spawn.session_id, LedgerEntry { pid, ..spawn.entry });
            }
        }
        self.answer(asked, answer, now);
        for event in held {
            self.take_core_event(event, now);
        }
    }

    fn rebind(&mut self, params: &RebindParams) -> Answer {
        let Some(entry) = self.ledger.get(&params.session_id) else {
            return answer_with(RebindResult { ok: false });
        };
        if let Some(before) = self.core_to_wire.insert(entry.core_pty_id, params.pty_id) {
            self.wire_to_core.remove(&before);
        }
        self.wire_to_core.insert(params.pty_id, entry.core_pty_id);
        answer_with(RebindResult { ok: true })
    }

    /// The app quits: end every agent, each in its own way.
    fn suspend_all(&mut self, params: &SuspendAllParams) -> Answer {
        if params.owner_epoch != self.owner_epoch {
            self.log(format!(
                "ignored a suspendAll for epoch {}, the owner epoch is {}",
                params.owner_epoch, self.owner_epoch
            ));
            return answer_with(SuspendAllResult {
                suspended: 0,
                ignored: true,
            });
        }
        let mut suspended = 0;
        for core_pty_id in self.pending_spawns.values() {
            if let Some(pending) = self.starting.get_mut(core_pty_id)
                && !std::mem::replace(&mut pending.ended, true)
            {
                suspended += 1;
            }
        }
        for (session_id, entry) in self.ledger.iter().filter(|(_, entry)| entry.is_alive()) {
            suspended += 1;
            let plan = params
                .sessions
                .iter()
                .rfind(|plan| plan.session_id == *session_id);
            let steps = plan
                .and_then(|plan| plan.exit_sequence.as_ref())
                .unwrap_or(&entry.exit_sequence);
            let ends_when_closed = plan.is_some_and(|plan| plan.console_close_is_graceful);
            self.effects.push(if ends_when_closed || steps.is_empty() {
                Effect::Command(kill(entry.core_pty_id))
            } else {
                Effect::TypeExit {
                    core_pty_id: entry.core_pty_id,
                    steps: steps.clone(),
                    alive: Arc::clone(&entry.alive),
                }
            });
        }
        answer_with(SuspendAllResult {
            suspended,
            ignored: false,
        })
    }

    fn retire_if_idle(&mut self, params: RetireIfIdleParams) -> Answer {
        let live_sessions = self.live_sessions();
        if params.daemon_pid != i64::from(self.process_id) {
            self.log(format!(
                "ignored a retireIfIdle for pid {}",
                params.daemon_pid
            ));
            return answer_with(RetireIfIdleResult {
                retired: false,
                live_sessions,
            });
        }
        self.retiring = live_sessions == 0;
        if self.retiring {
            self.log("retiring: the app asked, and no terminal is running");
            self.effects.push(Effect::Retire);
        }
        answer_with(RetireIfIdleResult {
            retired: self.retiring,
            live_sessions,
        })
    }

    fn watch_hooks(&mut self, params: WatchHooksParams) -> Answer {
        let home = Arc::clone(&self.home);
        let directory = home.path(&params.directory)?;
        let status_file = params
            .status_file
            .filter(|path| !path.is_empty())
            .map(|path| home.path(&path))
            .transpose()?;
        self.hook_watches.insert(params.session_id.clone());
        self.effects.push(Effect::WatchHooks(WatchHooksParams {
            session_id: params.session_id,
            directory,
            status_file,
        }));
        answer_with(WatchingResult { watching: true })
    }

    /// The last look at a session's hooks is over. As in the original, a watch that began meanwhile ends too.
    fn hooks_unwatched(
        &mut self,
        session_id: &str,
        was_watched: bool,
        after: AfterHooks,
        now: Millis,
    ) {
        if was_watched {
            self.hook_watches.remove(session_id);
        }
        match after {
            AfterHooks::Answer(asked) => {
                let answer = answer_with(WatchingResult { watching: false });
                self.answer(&asked, answer, now);
            }
            AfterHooks::Exit(event) => self.deliver_core_event(event, now),
        }
    }

    fn snapshot(&self, in_alt_screen: &HashSet<String>) -> HelperSnapshot {
        let sessions = self
            .ledger
            .iter()
            .map(|(session_id, entry)| HelperSessionRecord {
                session_id: session_id.clone(),
                task_id: entry.task_id.clone(),
                project_id: entry.project_id.clone(),
                pid: entry.pid,
                alive: entry.is_alive(),
                exit_code: entry.exit_code,
                wire_pty_id: self.core_to_wire.get(&entry.core_pty_id).copied(),
                in_alt_screen: in_alt_screen.contains(session_id),
            })
            .collect();
        HelperSnapshot {
            owner_epoch: self.owner_epoch,
            daemon_pid: self.process_id.into(),
            daemon_started_at: self.started_at.clone(),
            sessions,
            running: Some(self.running.iter().copied().collect()),
        }
    }

    /// Answer with a snapshot. A terminal that ended since it was made is told as ended, because its exit went
    /// out before this.
    fn answer_snapshot(&mut self, asked: &Asked, mut snapshot: HelperSnapshot, now: Millis) {
        for record in snapshot.sessions.iter_mut().filter(|record| record.alive) {
            let entry = self.ledger.get(&record.session_id);
            record.alive = entry.is_some_and(LedgerEntry::is_alive);
            record.exit_code = entry.and_then(|entry| entry.exit_code);
        }
        self.answer(asked, answer_with(snapshot), now);
    }
}

fn kill(core_pty_id: u64) -> PtyCommand {
    PtyCommand(Map::from_iter([
        ("type".to_owned(), "kill".into()),
        ("ptyId".to_owned(), core_pty_id.into()),
    ]))
}

fn refused(message: &str, code: &str) -> Value {
    json!({ "ok": false, "error": { "message": message, "code": code }, "previousScrollback": "" })
}

/// The link as the core's one renderer: what the core shows it goes over the connection.
struct FramedPort {
    server: Weak<Shared>,
    closed: AtomicBool,
    /// The core, which listens once.
    listener: OnceLock<PortListener>,
}

impl FramedPort {
    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    fn deliver(&self, message: PortMessage) {
        if let Some(listener) = self.listener.get().filter(|_| !self.is_closed()) {
            listener(PortInput::Message(message));
        }
    }
}

impl RendererPort for FramedPort {
    fn post_message(&self, message: PortMessage) {
        let Some(server) = self.server.upgrade() else {
            return;
        };
        server.with(|state, now| {
            if !self.is_closed() {
                state.send_port(message, now);
            }
        });
    }

    fn listen(&self, listener: PortListener) {
        // The core listens to a port once, so there is no other to keep.
        let _ = self.listener.set(listener);
    }
}

/// Sends what the file tail and the hook watcher read. They hold locks as they do, so nothing is handed out
/// before they let go.
struct Sink(Weak<Shared>);

impl EventSink for Sink {
    fn emit(&self, event: PtyEvent) -> u64 {
        let Some(server) = self.0.upgrade() else {
            return 0;
        };
        let now = (server.options.clock)();
        let mut state = lock(&server.state);
        let sent_at = state.endpoint.stats().send_offset;
        state.send_whole(HelperToLinkMessage::Event(event), &[], now);
        sent_at
    }

    fn settle(&self) {
        if let Some(server) = self.0.upgrade() {
            server.with(|_, _| ());
        }
    }

    fn may_send(&self) -> bool {
        self.0.upgrade().is_some_and(|server| {
            let state = lock(&server.state);
            state.endpoint.connected() && state.endpoint.stats().retained_bytes < TAIL_ROOM_BYTES
        })
    }
}

/// The locks, from the outside in: the core's own, the file tail's and the hook watcher's, then `state`. So
/// none of the three is ever called with `state` locked.
struct Shared {
    state: Mutex<State>,
    outbox: Outbox<Effect>,
    core: Arc<dyn PtyCore>,
    hooks: HookWatcher,
    tail: FileTail,
    home: Arc<Home>,
    patcher: Arc<JsonFilePatcher>,
    /// Closed once the last job that changes files is done.
    last_change: Mutex<Option<oneshot::Receiver<()>>>,
    options: HelperServerOptions,
    runtime: Handle,
}

/// The program on the host. Dropping it leaves its open connections running; [`Self::dispose`] ends them.
pub struct HelperServer(Arc<Shared>);

impl HelperServer {
    /// `make_core` makes the pty host core, which tells its events to what it is given. An event told before
    /// `make_core` returns is lost. It needs a Tokio runtime, and runs in the one it is made in.
    #[must_use]
    pub fn new(
        options: HelperServerOptions,
        make_core: impl FnOnce(CoreEvents) -> Arc<dyn PtyCore>,
    ) -> Self {
        Self(Arc::new_cyclic(|own: &Weak<Shared>| {
            let sink: Arc<dyn EventSink> = Arc::new(Sink(own.clone()));
            let server = own.clone();
            let core = make_core(Arc::new(move |event| {
                if let Some(server) = server.upgrade() {
                    server.with(|state, now| state.take_core_event(event, now));
                }
            }));
            let home = Arc::new(Home::new(&options.home_directory, options.process_id));
            Shared {
                state: Mutex::new(State::new(own.clone(), &options, Arc::clone(&home))),
                outbox: Outbox::default(),
                core,
                hooks: HookWatcher::new(
                    Arc::clone(&options.files),
                    Arc::clone(&sink),
                    HookWatcherLimits::default(),
                ),
                tail: FileTail::new(Arc::clone(&options.files), sink, FileTailLimits::default()),
                home,
                patcher: Arc::new(JsonFilePatcher::new(
                    Arc::clone(&options.files),
                    options.process_id,
                )),
                last_change: Mutex::default(),
                options,
                runtime: Handle::current(),
            }
        }))
    }

    /// Talk to whoever opened this connection.
    pub fn accept(&self, connection: Connection) {
        let shared = &self.0;
        let id = shared.with(|state, now| state.endpoint.attach(connection.output, now));
        let every = shared.options.endpoint.tick_interval();
        drive(
            &shared.runtime,
            Arc::clone(shared),
            id,
            connection.input,
            every,
        );
    }

    #[must_use]
    pub fn connected(&self) -> bool {
        lock(&self.0.state).endpoint.connected()
    }

    /// The terminals that run.
    #[must_use]
    pub fn live_session_count(&self) -> usize {
        lock(&self.0.state).live_ledger_count()
    }

    #[must_use]
    pub fn snapshot(&self) -> HelperSnapshot {
        let in_alt_screen = self.0.core.sessions_in_alt_screen();
        lock(&self.0.state).snapshot(&in_alt_screen)
    }

    /// Let go of the link. The terminals are the core's to end.
    pub fn dispose(&self) {
        self.0.hooks.dispose();
        self.0.tail.dispose();
        self.0
            .with(|state, _| state.endpoint.detach("the helper is shutting down"));
    }
}

impl Shared {
    /// Change the state, then hand out what came of it.
    fn with<T>(self: &Arc<Self>, change: impl FnOnce(&mut State, Millis) -> T) -> T {
        let now = (self.options.clock)();
        let given = {
            let mut state = lock(&self.state);
            let given = change(&mut state, now);
            state.finish(now);
            self.outbox.add(state.effects.drain(..));
            given
        };
        // The core calls from threads of its own.
        let _runtime = self.runtime.enter();
        self.outbox.hand_out(|effect| self.bring_about(effect));
        given
    }

    fn bring_about(self: &Arc<Self>, effect: Effect) {
        match effect {
            Effect::Log(line) => (self.options.log)(&line),
            Effect::Command(command) => self.core.handle_command(command),
            Effect::AttachPort(port) => self.core.attach_renderer_port(LINK_RENDERER_ID, port),
            Effect::Deliver(port, message) => port.deliver(message),
            Effect::HoldHooks(held) => self.hooks.set_held(held),
            Effect::ResendHooks => self.hooks.resend_unclaimed(),
            Effect::WatchHooks(params) => {
                self.hooks.watch(
                    &params.session_id,
                    &params.directory,
                    params.status_file.as_deref(),
                );
            }
            Effect::UnwatchHooks {
                session_id,
                was_watched,
                after,
            } => {
                let unwatched = self.hooks.unwatch(&session_id);
                let server = Arc::clone(self);
                self.runtime.spawn(async move {
                    unwatched.await;
                    server.with(|state, now| {
                        state.hooks_unwatched(&session_id, was_watched, after, now)
                    });
                });
            }
            Effect::DetachFiles => self.tail.mark_detached(),
            Effect::ResumeFiles(lost) => self.tail.resume_detached(lost),
            Effect::AskCore {
                method,
                params,
                after,
            } => self.ask_core(&method, params, after),
            Effect::Run {
                asked,
                method: HelperMethod::WatchFiles,
                params,
                ..
            } => match read(params).and_then(|params| self.watch_files(params)) {
                Ok(reading) => {
                    let server = Arc::clone(self);
                    self.runtime.spawn(async move {
                        let reading = reading.await;
                        let answer = answer_with(WatchFilesResult {
                            watching: true,
                            sizes: reading.sizes.clone(),
                            searching: Some(true),
                            restarts: Some(true),
                        });
                        server.with(|state, now| state.answer(&asked, answer, now));
                        // Only now may the session send, so its first chunk follows the answer.
                        drop(reading);
                    });
                }
                Err(error) => self.with(|state, now| state.answer(&asked, Err(error), now)),
            },
            Effect::Run {
                asked,
                method,
                params,
                raw,
            } => match self.start(method, params, &raw) {
                Ok(work) => self.answer_later(asked, work),
                Err(error) => self.with(|state, now| state.answer(&asked, Err(error), now)),
            },
            Effect::Snapshot {
                asked,
                mut snapshot,
            } => {
                let in_alt_screen = self.core.sessions_in_alt_screen();
                for record in &mut snapshot.sessions {
                    record.in_alt_screen = in_alt_screen.contains(&record.session_id);
                }
                self.with(|state, now| state.answer_snapshot(&asked, snapshot, now));
            }
            Effect::ProgramInfo {
                asked,
                live_sessions,
            } => {
                self.answer_later(asked, self.program_info(live_sessions));
            }
            Effect::TypeExit {
                core_pty_id,
                steps,
                alive,
            } => self.type_exit(core_pty_id, steps, alive),
            Effect::Retire => {
                let retire = Arc::clone(&self.options.retire);
                self.runtime.spawn(async move {
                    sleep(RETIRE_EXIT_DELAY).await;
                    retire();
                });
            }
        }
    }

    fn answer_later(self: &Arc<Self>, asked: Asked, work: Later<Answer>) {
        let server = Arc::clone(self);
        self.runtime.spawn(async move {
            let answer = work.await;
            server.with(|state, now| state.answer(&asked, answer, now));
        });
    }

    fn ask_core(self: &Arc<Self>, method: &str, params: Value, after: AfterCore) {
        let answer = self.core.handle_request(method, params);
        let server = Arc::clone(self);
        self.runtime.spawn(async move {
            let answer = answer.await;
            server.with(|state, now| match after {
                AfterCore::Answer(asked) => state.answer(&asked, answer, now),
                AfterCore::Spawn { asked, spawn } => {
                    state.finish_spawn(&asked, *spawn, answer, now)
                }
                AfterCore::Scrollback { asked, request_id } => {
                    let failure = state.failed_scrollbacks.remove(&request_id);
                    state.answer(&asked, failure.map_or(answer, Err), now);
                }
            });
        });
    }

    fn type_exit(&self, core_pty_id: u64, steps: Vec<ExitSequenceStep>, alive: Arc<AtomicBool>) {
        let pauses: f64 = steps
            .iter()
            .map(|step| match step {
                ExitSequenceStep::Keys(_) => 0.0,
                ExitSequenceStep::Pause(pause) => pause.delay_ms.get(),
            })
            .sum();
        let core = Arc::clone(&self.core);
        let write = move |data: &str| {
            core.handle_command(PtyCommand(Map::from_iter([
                ("type".to_owned(), "write".into()),
                ("ptyId".to_owned(), core_pty_id.into()),
                ("data".to_owned(), data.into()),
            ])));
        };
        (self.options.write_exit_steps)(Box::new(write), steps);
        let core = Arc::clone(&self.core);
        self.runtime.spawn(async move {
            sleep(timer_delay(pauses + EXIT_GRACE_MS)).await;
            if alive.load(Ordering::Acquire) {
                core.handle_command(kill(core_pty_id));
            }
        });
    }
}

impl Shared {
    /// Start a request that needs nothing of the state. Gives the work left to do.
    fn start(
        self: &Arc<Self>,
        method: HelperMethod,
        params: Value,
        raw: &Bytes,
    ) -> Result<Later<Answer>, RemoteError> {
        Ok(match method {
            HelperMethod::WriteFiles => self.write_files(read(params)?),
            HelperMethod::WriteFileRaw => {
                let WriteFileRawParams { path, mode } = read(params)?;
                let file = HostFileWrite {
                    path,
                    content: String::from_utf8_lossy(raw).into_owned(),
                    mode,
                    expect: None,
                    keep_existing_mode: None,
                };
                self.write_files(WriteFilesParams {
                    files: vec![file],
                    directories: None,
                })
            }
            HelperMethod::RemoveFiles => {
                let request: RemoveFilesParams = read(params)?;
                self.change_files(move |home, files| {
                    answer_with(home.remove_files(files, &request)?)
                })
            }
            HelperMethod::RemoveEmptyDirectories => {
                let PathsParams { paths } = read(params)?;
                self.change_files(move |home, files| {
                    answer_with(home.remove_empty_folders(files, &paths)?)
                })
            }
            HelperMethod::ReadFile => {
                let request: ReadFileParams = read(params)?;
                self.on_disk(move |home, files| answer_with(home.read_file(files, &request)?))
            }
            HelperMethod::PathPresence => {
                let PathsParams { paths } = read(params)?;
                self.on_disk(move |home, files| answer_with(home.presence(files, &paths)?))
            }
            HelperMethod::ListeningPorts => {
                let proc_directory = self.options.proc_directory.clone();
                self.on_disk(move |_, files| {
                    let ports = read_listening_ports(files, &proc_directory)?;
                    answer_with(ListeningPortsResult { ports })
                })
            }
            HelperMethod::JsonPatch => self.patch(read(params)?)?,
            HelperMethod::RunCommand => self.run_command(read(params)?)?,
            HelperMethod::UnwatchFiles => {
                let SessionParams { session_id } = read(params)?;
                let unwatched = self.tail.unwatch(&session_id);
                Box::pin(async move {
                    unwatched.await;
                    answer_with(WatchingResult { watching: false })
                })
            }
            HelperMethod::PruneVersions => self.prune_versions(read(params)?),
            // These are done before a request gets here.
            HelperMethod::HostInfo
            | HelperMethod::Snapshot
            | HelperMethod::ProgramInfo
            | HelperMethod::WatchFiles
            | HelperMethod::Rebind
            | HelperMethod::SuspendAll
            | HelperMethod::WatchHooks
            | HelperMethod::UnwatchHooks
            | HelperMethod::RetireIfIdle => {
                return Err(RemoteError::new(format!(
                    "{} was not taken",
                    method.as_str()
                )));
            }
        })
    }

    fn on_disk(
        &self,
        work: impl FnOnce(&Home, &dyn HostFiles) -> Answer + Send + 'static,
    ) -> Later<Answer> {
        let (home, files) = (Arc::clone(&self.home), Arc::clone(&self.options.files));
        Box::pin(async move { on_disk(&files, move |files| work(&home, files)).await })
    }

    /// Do a job that changes files after every one asked for before it, so two writes of one file never swap.
    fn change_files(
        &self,
        work: impl FnOnce(&Home, &dyn HostFiles) -> Answer + Send + 'static,
    ) -> Later<Answer> {
        let work = self.on_disk(work);
        let (running, done) = oneshot::channel::<()>();
        let before = lock(&self.last_change).replace(done);
        Box::pin(async move {
            if let Some(before) = before {
                // Its sender is only ever dropped, which is the end of that job.
                let _ = before.await;
            }
            let answer = work.await;
            drop(running);
            answer
        })
    }

    fn write_files(&self, request: WriteFilesParams) -> Later<Answer> {
        self.change_files(move |home, files| answer_with(home.write_files(files, &request)?))
    }

    fn patch(&self, request: JsonPatchRequest) -> Result<Later<Answer>, RemoteError> {
        let request = JsonPatchRequest {
            path: self.home.path(&request.path)?,
            ops: request.ops,
            lock_directory: self.optional_path(request.lock_directory)?,
        };
        let patcher = Arc::clone(&self.patcher);
        Ok(Box::pin(async move {
            answer_with(patcher.patch(request).await?)
        }))
    }

    /// A path in the home folder. An empty one counts as none.
    fn optional_path(&self, path: Option<String>) -> Result<Option<String>, RemoteError> {
        path.filter(|path| !path.is_empty())
            .map(|path| self.home.path(&path))
            .transpose()
    }

    fn run_command(&self, mut request: HostCommandRequest) -> Result<Later<Answer>, RemoteError> {
        let host = host_info(self.home.folder(), &self.options.base_env);
        let options = HostCommandOptions {
            cwd: self.optional_path(request.cwd.take())?.unwrap_or(host.home),
            shell_path: host.shell_path,
            base_env: without_ssh_session(&self.options.base_env),
        };
        let (files, programs) = (
            Arc::clone(&self.options.files),
            Arc::clone(&self.options.programs),
        );
        Ok(Box::pin(async move {
            answer_with(run_host_command(&request, options, &files, &*programs).await)
        }))
    }

    /// The session sends nothing from this call until the sizes it gives are dropped.
    fn watch_files(
        &self,
        mut params: WatchFilesParams,
    ) -> Result<impl Future<Output = HeldSizes> + Send + use<>, RemoteError> {
        for file in &mut params.files {
            file.path = self.home.path(&file.path)?;
        }
        let mut searches = params.searches.unwrap_or_default();
        for search in &mut searches {
            search.directory = self.home.path(&search.directory)?;
        }
        self.tail
            .watch(&params.session_id, &params.files, &searches)?;
        Ok(self.tail.sizes(&params.session_id))
    }

    /// The folder of all versions, and the name of the one that runs.
    fn versions(&self) -> Option<(String, String)> {
        let directory = self.options.program_directory.as_deref()?;
        let directory = resolve("/", directory);
        Some((
            folder_of(&directory).to_owned(),
            base_name(&directory).to_owned(),
        ))
    }

    fn program_info(&self, live_sessions: u64) -> Later<Answer> {
        let started_at = lock(&self.state).started_at.clone();
        let versions = self.versions();
        self.on_disk(move |_, files| {
            let (root, version) = versions.unzip();
            let installed = root.map_or_else(
                || Ok(Vec::new()),
                |root| list_installed_versions(files, &root),
            )?;
            answer_with(HostProgramInfo {
                version,
                started_at,
                live_sessions,
                installed_versions: installed
                    .into_iter()
                    .map(|installed| installed.version)
                    .collect(),
            })
        })
    }

    fn prune_versions(self: &Arc<Self>, params: PruneVersionsParams) -> Later<Answer> {
        let Some((root, running)) = self.versions() else {
            let answer = answer_with(PruneVersionsResult {
                removed: Vec::new(),
            });
            return Box::pin(async move { answer });
        };
        let mut keep: HashSet<String> = params.keep.into_iter().collect();
        keep.insert(running);
        let older_than_days = params.older_than_days.get();
        let server = Arc::clone(self);
        self.on_disk(move |_, files| {
            let removed = prune_old_versions(files, &root, &keep, older_than_days, files.now_ms())?;
            if !removed.is_empty() {
                server.with(|state, _| {
                    state.log(format!("pruned program versions: {}", removed.join(", ")))
                });
            }
            answer_with(PruneVersionsResult { removed })
        })
    }
}

impl ConnectionOwner for Shared {
    fn stream_event(self: &Arc<Self>, id: ConnectionId, event: StreamEvent) -> bool {
        self.with(|state, _| feed(&mut state.endpoint, id, event));
        lock(&self.state).endpoint.holds(id)
    }

    fn tick(self: &Arc<Self>, id: ConnectionId) -> bool {
        self.with(|state, now| state.endpoint.tick(id, now));
        lock(&self.state).endpoint.holds(id)
    }
}

#[cfg(test)]
mod lost_output {
    use super::*;

    struct NoFiles;

    impl ProgramStarter for NoFiles {
        fn start(
            &self,
            start: crate::process::ProgramStart,
        ) -> Result<crate::process::RunningProgram, RemoteError> {
            Err(RemoteError::new(format!("{} is not to run", start.program)))
        }
    }

    /// What the app never got of two connections is one stretch, so the transcripts are sent again from its start.
    #[test]
    fn two_losses_before_the_app_is_back_are_one_stretch() {
        let outside = HelperOutside {
            files: Arc::new(crate::helper::host_files::Disk),
            programs: Arc::new(NoFiles),
            write_exit_steps: Arc::new(|_, _| {}),
            fish_start_args: Vec::new(),
        };
        let options =
            HelperServerOptions::new("/home/dev", IndexMap::new(), 1, Arc::new(|| 0), outside);
        let home = Arc::new(Home::new("/home/dev", 1));
        let mut state = State::new(Weak::new(), &options, home);
        let gap = |direction, cause, lost_from, lost_to| GapInfo {
            direction,
            cause,
            lost_from,
            lost_to,
        };
        state.on_gap(gap(GapDirection::Outgoing, GapCause::Retention, 100, 200));
        state.on_gap(gap(GapDirection::Outgoing, GapCause::PeerAhead, 50, 90));
        state.on_gap(gap(GapDirection::Incoming, GapCause::Retention, 0, 900));
        let lost = state.lost_range.map(|range| (range.from, range.to));
        assert_eq!(lost, Some((0, 200)));
    }
}
