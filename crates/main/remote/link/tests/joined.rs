//! The link and the helper together, over connections in memory. The cases come from the original's own tests:
//! `remote-link-gate`, `remote-link-review-fixes`, `remote-large-reply` and `remote-backfill-pacing`.

use crate::support;

use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use bytes::Bytes;
use indexmap::IndexMap;
use kangentic_remote_link::Later;
use kangentic_remote_link::connection::{Clock, Connection, StreamEvent};
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::helper::helper_server::{
    CoreEvents, HelperOutside, HelperServer, HelperServerOptions, PtyCore,
};
use kangentic_remote_link::helper::host_files::HostFiles;
use kangentic_remote_link::link::link_hub::{CommandRoute, LinkHub, RequestRoute, Routes};
use kangentic_remote_link::link::remote_link::{
    Answer, LinkOutput, Reconnect, RemoteLink, RemoteLinkIdentity, RemoteLinkOptions,
    RemoteLinkState,
};
use kangentic_remote_link::link::{PortListener, RendererPort};
use kangentic_remote_link::process::{ProgramEvent, ProgramExit};
use kangentic_remote_link::protocol::messages::{HelperMethod, PortMessage, PtyCommand, PtyEvent};
use kangentic_remote_link::protocol::resume_endpoint::{EndpointLimits, LinkStream};
use serde_json::{Value, json};
use support::programs::FakePrograms;
use support::wire::{Cut, brings, oversized_frame, slow_wire, wire};
use support::{MemoryFiles, type_exit_steps};
use tokio::sync::watch;
use tokio::time::sleep;

/// A core whose agents start at once, or once the test lets them.
struct FakeCore {
    events: OnceLock<CoreEvents>,
    commands: Mutex<Vec<Value>>,
    port: Mutex<Option<Arc<dyn RendererPort>>>,
    may_start: watch::Sender<bool>,
    scrollback: Mutex<String>,
    /// An agent that ends as it starts tells so before its start is answered.
    ends_at_once: Mutex<bool>,
    /// The lines the helper wrote to its log.
    log: Arc<Mutex<Vec<String>>>,
    /// The largest message the helper splits, when a test needs a small one.
    split_limit: Mutex<Option<usize>>,
    /// The helper was not started from a folder of an installed version.
    is_no_install: Mutex<bool>,
}

impl FakeCore {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            events: OnceLock::new(),
            commands: Mutex::default(),
            port: Mutex::default(),
            may_start: watch::Sender::new(true),
            scrollback: Mutex::default(),
            ends_at_once: Mutex::default(),
            log: Arc::default(),
            split_limit: Mutex::default(),
            is_no_install: Mutex::default(),
        })
    }

    fn tell(&self, event: Value) {
        self.events.get().unwrap()(serde_json::from_value::<PtyEvent>(event).unwrap());
    }

    fn exit(&self, session: &str, pty_id: u64, exit_code: i64) {
        self.tell(exit(session, pty_id, exit_code));
    }

    fn print(&self, session: &str, data: &str) {
        let port = self.port.lock().unwrap().clone().unwrap();
        let message = json!({ "type": "data", "sessionId": session, "data": data });
        port.post_message(serde_json::from_value(message).unwrap());
    }

    fn commands_of(&self, kind: &str) -> Vec<Value> {
        let commands = self.commands.lock().unwrap();
        commands
            .iter()
            .filter(|command| command["type"] == kind)
            .cloned()
            .collect()
    }
}

fn exit(session: &str, pty_id: u64, exit_code: i64) -> Value {
    json!({ "type": "exit", "ptyId": pty_id, "sessionId": session, "exitCode": exit_code, "signal": null })
}

impl PtyCore for FakeCore {
    fn handle_command(&self, command: PtyCommand) {
        self.commands
            .lock()
            .unwrap()
            .push(serde_json::to_value(command).unwrap());
    }

    fn handle_request(&self, method: &str, params: Value) -> Later<Answer> {
        if method == "spawn" {
            if *self.ends_at_once.lock().unwrap() {
                self.exit(
                    params["sessionId"].as_str().unwrap(),
                    params["ptyId"].as_u64().unwrap(),
                    1,
                );
            }
            let mut may_start = self.may_start.subscribe();
            return Box::pin(async move {
                may_start.wait_for(|may| *may).await.unwrap();
                Ok(Some(
                    json!({ "ok": true, "pid": 4242, "previousScrollback": "" }),
                ))
            });
        }
        let text = self.scrollback.lock().unwrap().clone();
        Box::pin(async move { Ok(Some(text.into())) })
    }

    fn attach_renderer_port(&self, _renderer_id: u64, port: Arc<dyn RendererPort>) {
        *self.port.lock().unwrap() = Some(port);
    }

    fn sessions_in_alt_screen(&self) -> HashSet<String> {
        HashSet::new()
    }
}

/// A host: its helper, and the last connection to it.
struct Host {
    helper: Mutex<HelperServer>,
    core: Arc<FakeCore>,
    cut: Mutex<Option<Cut>>,
    disk: MemoryFiles,
    programs: FakePrograms,
    /// How many more bytes the next connection carries to the link.
    budget: Mutex<Option<usize>>,
}

fn clock_of(disk: &MemoryFiles) -> Clock {
    let disk = disk.clone();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a small whole number"
    )]
    Arc::new(move || disk.now_ms() as u64)
}

fn helper(
    disk: &MemoryFiles,
    programs: &FakePrograms,
    core: &Arc<FakeCore>,
    limits: EndpointLimits,
) -> HelperServer {
    let env = [("HOME", "/home/dev"), ("SSH_TTY", "/dev/pts/1")]
        .map(|(name, value)| (name.to_owned(), value.to_owned()));
    let outside = HelperOutside {
        files: Arc::new(disk.clone()),
        programs: Arc::new(programs.clone()),
        write_exit_steps: Arc::new(type_exit_steps),
        fish_start_args: Vec::new(),
    };
    let mut options = HelperServerOptions::new(
        "/home/dev",
        IndexMap::from(env),
        4242,
        clock_of(disk),
        outside,
    );
    options.endpoint = limits;
    if !*core.is_no_install.lock().unwrap() {
        options.program_directory = Some("/home/dev/.kangentic/host/2.0.0".to_owned());
    }
    if let Some(limit) = *core.split_limit.lock().unwrap() {
        options.max_split_message_bytes = limit;
    }
    let log = Arc::clone(&core.log);
    options.log = Arc::new(move |line| log.lock().unwrap().push(line.to_owned()));
    let core = Arc::clone(core);
    HelperServer::new(options, move |events| {
        assert!(core.events.set(events).is_ok());
        core
    })
}

/// Keeps one frame for a resume, so a drop loses what was on its way.
fn forgetful() -> EndpointLimits {
    EndpointLimits {
        retain_limit_bytes: 1,
        ..EndpointLimits::default()
    }
}

/// Passes this many bytes on, and swallows the rest.
struct Budgeted {
    output: Box<dyn LinkStream>,
    left: usize,
}

impl LinkStream for Budgeted {
    fn write(&mut self, mut bytes: Bytes) {
        bytes.truncate(self.left);
        self.left -= bytes.len();
        if !bytes.is_empty() {
            self.output.write(bytes);
        }
    }

    fn queued_bytes(&self) -> usize {
        self.output.queued_bytes()
    }

    fn end(&mut self, destroy_after: Duration) {
        self.output.end(destroy_after);
    }

    fn destroy(&mut self) {
        self.output.destroy();
    }
}

impl Host {
    fn new(limits: EndpointLimits) -> Arc<Self> {
        Self::with_core(limits, FakeCore::new())
    }

    fn with_core(limits: EndpointLimits, core: Arc<FakeCore>) -> Arc<Self> {
        let (disk, programs) = (MemoryFiles::new(), FakePrograms::default());
        Arc::new(Self {
            helper: Mutex::new(helper(&disk, &programs, &core, limits)),
            core,
            cut: Mutex::default(),
            disk,
            programs,
            budget: Mutex::default(),
        })
    }

    fn dial(&self) -> Connection {
        let (link_side, mut host_side, cut) = wire();
        if let Some(left) = self.budget.lock().unwrap().take() {
            host_side.output = Box::new(Budgeted {
                output: host_side.output,
                left,
            });
        }
        *self.cut.lock().unwrap() = Some(cut);
        self.helper.lock().unwrap().accept(host_side);
        link_side
    }

    fn drop_connection(&self) {
        self.cut.lock().unwrap().take().unwrap().now();
    }

    fn live(&self) -> usize {
        self.helper.lock().unwrap().live_session_count()
    }

    fn options(self: &Arc<Self>, install: &str, boot: &str) -> RemoteLinkOptions {
        let identity = RemoteLinkIdentity {
            install_id: install.to_owned(),
            boot_id: boot.to_owned(),
            label: format!("the computer of {install}"),
        };
        let host = Arc::clone(self);
        let connect = Arc::new(move || {
            let connection = host.dial();
            Box::pin(async move { Ok(connection) }) as Later<Result<Connection, RemoteError>>
        });
        let mut options = RemoteLinkOptions::new(identity, connect, clock_of(&self.disk));
        options.reconnect = Reconnect {
            initial_delay: Duration::from_millis(100),
            max_delay: Duration::from_millis(400),
        };
        options
    }

    async fn link(self: &Arc<Self>, install: &str, boot: &str) -> Linked {
        Linked::start(self.options(install, boot)).await
    }
}

/// A started link, and what it told.
struct Linked {
    link: RemoteLink,
    told: Arc<Mutex<Vec<LinkOutput>>>,
}

impl Linked {
    async fn start(options: RemoteLinkOptions) -> Self {
        let told: Arc<Mutex<Vec<LinkOutput>>> = Arc::default();
        let into = Arc::clone(&told);
        let link = RemoteLink::new(
            options,
            Arc::new(move |output| into.lock().unwrap().push(output)),
        );
        link.start();
        pass(20).await;
        Self { link, told }
    }

    fn told<T>(&self, pick: impl Fn(&LinkOutput) -> Option<T>) -> Vec<T> {
        self.told.lock().unwrap().iter().filter_map(pick).collect()
    }

    fn exits(&self) -> Vec<Value> {
        self.told(|output| match output {
            LinkOutput::Event(event) if event.kind() == "exit" => {
                Some(event.get("exitCode").unwrap().clone())
            }
            _ => None,
        })
    }

    async fn spawn(&self, session: &str, pty_id: u64) -> Value {
        self.link
            .request("spawn", spawn(session, pty_id), None)
            .await
            .unwrap()
            .unwrap()
    }

    async fn ask(&self, method: HelperMethod, params: Value) -> Result<Value, RemoteError> {
        self.link
            .request_helper(method, params, None)
            .await
            .map(Option::unwrap)
    }
}

fn spawn(session: &str, pty_id: u64) -> Value {
    json!({
        "ptyId": pty_id, "sessionId": session, "projectId": "project-1", "taskId": format!("task of {session}"),
        "file": "mock-agent", "args": [], "hostId": "host",
    })
}

async fn pass(ms: u64) {
    sleep(Duration::from_millis(ms)).await;
}

#[derive(Default)]
struct Shown(Mutex<Vec<Value>>);

impl RendererPort for Shown {
    fn post_message(&self, message: PortMessage) {
        self.0
            .lock()
            .unwrap()
            .push(serde_json::to_value(message).unwrap());
    }

    fn listen(&self, _listener: PortListener) {}
}

#[tokio::test(start_paused = true)]
async fn a_terminal_survives_a_dropped_connection() {
    let host = Host::new(EndpointLimits::default());
    let linked = host.link("install-a", "boot-1").await;
    let window = Arc::new(Shown::default());
    linked.link.attach_renderer_port(1, window.clone());
    let focus = json!({ "type": "setRendererFocus", "rendererId": 1, "sessionIds": ["s1"] });
    linked
        .link
        .post(serde_json::from_value(focus).unwrap())
        .unwrap();
    assert_eq!(linked.spawn("s1", 41).await["pid"], 4242);
    host.core.print("s1", "hello");
    pass(5).await;
    let hello = json!({ "type": "data", "sessionId": "s1", "data": "hello" });
    assert_eq!(*window.0.lock().unwrap(), [hello]);

    host.drop_connection();
    pass(10).await;
    assert_eq!(linked.link.state(), RemoteLinkState::Reconnecting);
    assert_eq!(host.live(), 1);
    host.core.exit("s1", 1, 7);
    pass(400).await;
    assert_eq!(linked.link.state(), RemoteLinkState::Connected);
    pass(2000).await;
    assert_eq!(linked.exits(), [7]);
    assert_eq!(host.helper.lock().unwrap().snapshot().owner_epoch, 2);
    assert_eq!(host.core.commands_of("kill"), [Value::Null; 0]);
}

#[tokio::test(start_paused = true)]
async fn an_exit_the_stream_lost_comes_from_the_snapshot() {
    let host = Host::new(forgetful());
    let linked = host.link("install-a", "boot-1").await;
    linked.spawn("s1", 41).await;
    linked.spawn("s2", 42).await;
    host.drop_connection();
    pass(10).await;
    host.core.exit("s1", 1, 3);
    for index in 0..5 {
        host.core.tell(json!({ "type": "noise", "index": index }));
    }
    pass(400).await;
    assert_eq!(linked.exits(), [3]);
}

#[tokio::test(start_paused = true)]
async fn sessions_are_lost_with_the_program_that_held_them() {
    let host = Host::new(EndpointLimits::default());
    let linked = host.link("install-a", "boot-1").await;
    linked.spawn("s1", 41).await;
    host.drop_connection();
    let empty = helper(
        &host.disk,
        &host.programs,
        &FakeCore::new(),
        EndpointLimits::default(),
    );
    *host.helper.lock().unwrap() = empty;
    pass(400).await;
    let lost = linked.told(|output| match output {
        LinkOutput::SessionsLost(lost) => Some(lost.clone()),
        _ => None,
    });
    assert_eq!(lost, [["s1"]]);
}

#[tokio::test(start_paused = true)]
async fn another_installation_is_turned_away_and_a_restart_takes_over() {
    let host = Host::new(EndpointLimits::default());
    let owner = host.link("install-a", "boot-1").await;
    owner.spawn("s1", 41).await;
    let stranger = host.link("install-b", "boot-9").await;
    let details = stranger.told(|output| match output {
        LinkOutput::State { detail, .. } => detail.clone(),
        _ => None,
    });
    let refusal = "in use by another Kangentic installation (the computer of install-a)";
    assert!(
        details.iter().any(|detail| detail.contains(refusal)),
        "{details:?}"
    );
    assert_eq!(owner.link.state(), RemoteLinkState::Connected);
    stranger.link.stop();

    owner.link.stop();
    pass(10).await;
    let restarted = host.link("install-a", "boot-2").await;
    let adoptable = restarted.told(|output| match output {
        LinkOutput::Adoptable(records) => Some(records[0].session_id.clone()),
        _ => None,
    });
    assert_eq!(adoptable, ["s1"]);
    assert_eq!(host.live(), 1);
}

fn hub() -> LinkHub {
    let routes = Routes {
        command: |kind| (kind == "write" || kind == "kill").then_some(CommandRoute::ByPty),
        request: |method| (method == "spawn").then_some(RequestRoute::Spawn),
    };
    LinkHub::new(routes, Arc::new(|_| {}))
}

#[tokio::test(start_paused = true)]
async fn a_restarted_app_writes_to_the_terminal_it_left() {
    let host = Host::new(EndpointLimits::default());
    let first = hub();
    first.add_host("host", host.options("install-a", "boot-1"), &[]);
    first.request("spawn", spawn("s1", 41), None).await.unwrap();
    first.remove_host("host");
    pass(10).await;
    let second = hub();
    let route = serde_json::from_value(json!({ "sessionId": "s1", "ptyId": 90 })).unwrap();
    second.add_host("host", host.options("install-a", "boot-2"), &[route]);
    pass(20).await;
    let write = json!({ "type": "write", "ptyId": 90, "data": "typed after the restart" });
    second
        .post(&serde_json::from_value(write).unwrap())
        .unwrap();
    pass(5).await;
    let written = json!({ "type": "write", "ptyId": 1, "data": "typed after the restart" });
    assert_eq!(host.core.commands_of("write"), [written]);
}

#[tokio::test(start_paused = true)]
async fn an_agent_whose_start_nobody_waited_for_is_ended() {
    let host = Host::new(EndpointLimits::default());
    host.core.may_start.send_replace(false);
    let hub = hub();
    let mut options = host.options("install-a", "boot-1");
    options.request_timeout = Duration::from_millis(200);
    hub.add_host("host", options, &[]);
    let error = hub
        .request("spawn", spawn("s1", 41), None)
        .await
        .unwrap_err();
    assert_eq!(error.code.as_deref(), Some("HOST_NO_ANSWER"));
    pass(5).await;
    host.core.may_start.send_replace(true);
    pass(5).await;
    assert_eq!(
        host.core.commands_of("kill"),
        [json!({ "type": "kill", "ptyId": 1 })]
    );
    assert_eq!(host.live(), 0);
}

#[tokio::test(start_paused = true)]
async fn an_agent_that_ends_as_it_starts_is_told_of_after_its_start() {
    let host = Host::new(EndpointLimits::default());
    *host.core.ends_at_once.lock().unwrap() = true;
    let linked = host.link("install-a", "boot-1").await;
    assert_eq!(linked.spawn("s1", 41).await["ok"], true);
    pass(5).await;
    assert_eq!(linked.exits(), [1]);
    assert_eq!(host.live(), 0);
}

/// Box drawing and color, as a full-screen agent prints it: far larger in bytes and in JSON than in letters.
fn screen() -> String {
    "\u{1b}[38;5;208m\u{250c}\u{2500}\u{2500}\u{2510}\u{1b}[0m \u{2502} working \u{2502}\r\n"
        .repeat(30_000)
}

#[tokio::test(start_paused = true)]
async fn a_terminal_larger_than_a_frame_arrives_whole() {
    let host = Host::new(EndpointLimits::default());
    let screen = screen();
    assert!(screen.len() > 1024 * 1024);
    host.core.scrollback.lock().unwrap().clone_from(&screen);
    // The first connection ends in the middle of the second part.
    *host.budget.lock().unwrap() = Some(700_000);
    let linked = host.link("install-a", "boot-1").await;
    let answer = linked
        .link
        .request("getRawScrollback", json!({ "sessionId": "s1" }), None);
    pass(20).await;
    host.drop_connection();
    assert_eq!(answer.await.unwrap(), Some(screen.into()));
    let faults = linked.told(|output| matches!(output, LinkOutput::Event(_)).then_some(()));
    assert_eq!(faults, []);
}

#[tokio::test(start_paused = true)]
async fn a_long_transcript_leaves_room_for_every_answer_on_a_slow_link() {
    const BYTES_PER_SECOND: usize = 700_000;
    const QUEUE_CAP_BYTES: usize = 600_000;
    let host = Host::new(EndpointLimits {
        max_writable_bytes: QUEUE_CAP_BYTES,
        retain_limit_bytes: QUEUE_CAP_BYTES,
        ..EndpointLimits::default()
    });
    let transcript = "a line of a conversation\n".repeat(48_000);
    host.disk
        .write_text("/home/dev/transcript.jsonl", &transcript);
    let dials: Arc<Mutex<usize>> = Arc::default();
    let mut options = host.options("install-a", "boot-1");
    options.connect = {
        let (host, dials) = (Arc::clone(&host), Arc::clone(&dials));
        Arc::new(move || {
            *dials.lock().unwrap() += 1;
            let (link_side, host_side) = slow_wire(BYTES_PER_SECOND);
            host.helper.lock().unwrap().accept(host_side);
            Box::pin(async move { Ok(link_side) })
        })
    };
    options.request_timeout = Duration::from_secs(10);
    let linked = Linked::start(options).await;
    let watch = json!({ "sessionId": "s1", "files": [{ "key": "0", "path": "/home/dev/transcript.jsonl" }] });
    linked.ask(HelperMethod::WatchFiles, watch).await.unwrap();
    let mut answers = 0;
    let copied = || -> Vec<u8> {
        let chunks = linked.told(|output| match output {
            LinkOutput::Event(event) if event.kind() == "fileChunk" => Some(event.clone()),
            _ => None,
        });
        chunks.iter().fold(Vec::new(), |mut copy, chunk| {
            assert_eq!(chunk.count("offset"), Some(copy.len() as u64));
            copy.extend(BASE64.decode(chunk.text("data").unwrap()).unwrap());
            copy
        })
    };
    for _ in 0..100 {
        if copied().len() >= transcript.len() {
            break;
        }
        linked.ask(HelperMethod::HostInfo, json!({})).await.unwrap();
        answers += 1;
        pass(100).await;
    }
    assert!(copied() == transcript.as_bytes());
    assert!(answers > 5, "{answers} answers");
    assert_eq!(*dials.lock().unwrap(), 1);
}

#[tokio::test(start_paused = true)]
async fn old_versions_go_and_the_running_one_stays() {
    const DAY_MS: f64 = 86_400_000.0;
    let host = Host::new(EndpointLimits::default());
    for version in ["1.0.0", "1.5.0", "2.0.0"] {
        let marker = format!("/home/dev/.kangentic/host/{version}/.complete");
        host.disk.write_text(&marker, "");
        host.disk
            .set_modified(&marker, host.disk.now_ms() - 40.0 * DAY_MS);
    }
    let linked = host.link("install-a", "boot-1").await;
    let prune = json!({ "keep": ["1.5.0"], "olderThanDays": 30 });
    let pruned = linked
        .ask(HelperMethod::PruneVersions, prune)
        .await
        .unwrap();
    assert_eq!(pruned, json!({ "removed": ["1.0.0"] }));
    let info = linked
        .ask(HelperMethod::ProgramInfo, json!({}))
        .await
        .unwrap();
    assert_eq!(info["version"], "2.0.0");
    assert_eq!(info["installedVersions"], json!(["1.5.0", "2.0.0"]));
}

#[tokio::test(start_paused = true)]
async fn a_command_runs_in_the_home_folder_without_the_ssh_session() {
    let host = Host::new(EndpointLimits::default());
    host.disk.write_text("/home/dev/kept", "");
    let linked = host.link("install-a", "boot-1").await;
    let command = json!({ "file": "tool", "args": ["--version"], "timeoutMs": 1000 });
    let answer = linked
        .link
        .request_helper(HelperMethod::RunCommand, command, None);
    pass(5).await;
    let program = host.programs.started().unwrap();
    assert_eq!(program.start.folder.as_deref(), Some("/home/dev"));
    assert_eq!(program.start.env.get("HOME").unwrap(), "/home/dev");
    assert_eq!(program.start.env.get("SSH_TTY"), None);
    program
        .prints("__KANGENTIC_BEGIN__\n1.2.3\n__KANGENTIC_END__ 0\n")
        .await;
    program
        .does(ProgramEvent::Closed(ProgramExit::Code(0)))
        .await;
    let answer = answer.await.unwrap().unwrap();
    assert_eq!(answer["stdout"], "1.2.3");
}

/// The core's threads tell of output while the app types, so every lock is taken from both sides.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_core_with_threads_of_its_own_never_locks_the_helper_up() {
    let host = Host::new(EndpointLimits::default());
    host.disk.write_text("/home/dev/hooks/1.rec", "a\nb\nc\n{}");
    let linked = host.link("install-a", "boot-1").await;
    linked.spawn("s1", 41).await;
    let hooks = json!({ "sessionId": "s1", "directory": "/home/dev/hooks" });
    let printing: Vec<_> = (0..4)
        .map(|index| {
            let core = Arc::clone(&host.core);
            std::thread::spawn(move || {
                for count in 0..200 {
                    core.print("s1", "output");
                    core.tell(json!({ "type": "noise", "from": index, "count": count }));
                }
            })
        })
        .collect();
    for _ in 0..50 {
        let write = json!({ "type": "write", "ptyId": 41, "data": "x" });
        linked
            .link
            .post(serde_json::from_value(write).unwrap())
            .unwrap();
        linked
            .ask(HelperMethod::WatchHooks, hooks.clone())
            .await
            .unwrap();
        linked.ask(HelperMethod::Snapshot, json!({})).await.unwrap();
        linked
            .ask(HelperMethod::UnwatchHooks, hooks.clone())
            .await
            .unwrap();
    }
    for thread in printing {
        thread.join().unwrap();
    }
    linked.ask(HelperMethod::Snapshot, json!({})).await.unwrap();
    let told = |from: u64| {
        linked.told(move |output| match output {
            LinkOutput::Event(event) if event.count("from") == Some(from) => event.count("count"),
            _ => None,
        })
    };
    for from in 0..4 {
        assert_eq!(told(from), (0..200).collect::<Vec<u64>>());
    }
    assert_eq!(host.core.commands_of("write").len(), 50);
}

/// The helper can be newer or older than the app, so a request it cannot read gets an answer that says why.
/// A request left without one would keep its caller waiting.
#[tokio::test(start_paused = true)]
async fn a_request_the_helper_cannot_read_is_answered_with_why() {
    let host = Host::new(EndpointLimits::default());
    let linked = host.link("install-a", "boot-1").await;
    let unreadable = "the request's parameters cannot be read: ";
    for method in [HelperMethod::ReadFile, HelperMethod::UnwatchHooks] {
        let error = linked.ask(method, json!({})).await.unwrap_err();
        assert_eq!(error.name, "TypeError", "{method:?}");
        assert!(error.message.starts_with(unreadable), "{}", error.message);
    }
    let error = linked
        .link
        .request("spawn", json!(7), None)
        .await
        .unwrap_err();
    assert!(error.message.starts_with(unreadable), "{}", error.message);
    let error = linked
        .link
        .request("spawn", json!({ "sessionId": "s1" }), None)
        .await
        .unwrap_err();
    assert_eq!(error.message, "the spawn names no PTY");
    assert_eq!(host.live(), 0);
    // Parameters that name no request have their replay answered all the same.
    let replay = linked
        .link
        .request("getScrollbackForRenderer", json!(7), None)
        .await;
    assert!(replay.is_ok(), "{replay:?}");
}

/// An event that names its terminal by the session alone still comes after the start it belongs to.
#[tokio::test(start_paused = true)]
async fn what_is_told_of_a_session_as_it_starts_comes_after_its_start() {
    let host = Host::new(EndpointLimits::default());
    host.core.may_start.send_replace(false);
    let linked = host.link("install-a", "boot-1").await;
    let started = linked.link.request("spawn", spawn("s1", 41), None);
    pass(5).await;
    host.core
        .tell(json!({ "type": "early", "sessionId": "s1" }));
    pass(5).await;
    let early = || {
        linked.told(|output| match output {
            LinkOutput::Event(event) if event.kind() == "early" => Some(()),
            _ => None,
        })
    };
    assert_eq!(early().len(), 0);
    host.core.may_start.send_replace(true);
    started.await.unwrap();
    pass(5).await;
    assert_eq!(early().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn what_fits_no_message_is_logged_and_the_link_goes_on() {
    let core = FakeCore::new();
    *core.split_limit.lock().unwrap() = Some(1024 * 1024);
    let host = Host::with_core(EndpointLimits::default(), core);
    let linked = host.link("install-a", "boot-1").await;
    let window = Arc::new(Shown::default());
    linked.link.attach_renderer_port(1, window.clone());
    let focus = json!({ "type": "setRendererFocus", "rendererId": 1, "sessionIds": ["s1"] });
    linked
        .link
        .post(serde_json::from_value(focus).unwrap())
        .unwrap();
    linked.spawn("s1", 41).await;
    host.core
        .tell(json!({ "type": "huge", "data": "x".repeat(300 * 1024) }));
    host.core.print("s1", &"y".repeat(2 * 1024 * 1024));
    host.core.print("s1", "after");
    pass(5).await;
    let log = host.core.log.lock().unwrap().clone();
    let thrown: Vec<&String> = log
        .iter()
        .filter(|line| line.starts_with("a handler threw: "))
        .collect();
    assert_eq!(thrown.len(), 2, "{log:?}");
    assert!(thrown[0].contains("FrameTooLargeError"), "{thrown:?}");
    let after = json!({ "type": "data", "sessionId": "s1", "data": "after" });
    assert_eq!(*window.0.lock().unwrap(), [after]);
    assert_eq!(linked.link.state(), RemoteLinkState::Connected);
}

/// A terminal's id that is no number names no terminal, so nothing is typed anywhere.
#[tokio::test(start_paused = true)]
async fn a_command_whose_terminal_is_no_number_reaches_no_terminal() {
    let host = Host::new(EndpointLimits::default());
    let linked = host.link("install-a", "boot-1").await;
    linked.spawn("s1", 41).await;
    for pty_id in [json!("41"), json!(41)] {
        let write = json!({ "type": "write", "ptyId": pty_id, "data": "x" });
        linked
            .link
            .post(serde_json::from_value(write).unwrap())
            .unwrap();
    }
    pass(5).await;
    let written = json!({ "type": "write", "ptyId": 1, "data": "x" });
    assert_eq!(host.core.commands_of("write"), [written]);
}

#[tokio::test(start_paused = true)]
async fn a_damaged_connection_to_the_helper_is_ended_with_why() {
    let host = Host::new(EndpointLimits::default());
    let damaged = vec![StreamEvent::Data(oversized_frame())];
    host.helper.lock().unwrap().accept(brings(damaged));
    pass(5).await;
    let log = host.core.log.lock().unwrap().clone();
    let why = "connection ended: the stream is damaged (too-large: ";
    assert!(log.iter().any(|line| line.starts_with(why)), "{log:?}");
}

#[tokio::test(start_paused = true)]
async fn a_helper_that_is_no_install_names_no_version() {
    let core = FakeCore::new();
    *core.is_no_install.lock().unwrap() = true;
    let host = Host::with_core(EndpointLimits::default(), core);
    let linked = host.link("install-a", "boot-1").await;
    let info = linked
        .ask(HelperMethod::ProgramInfo, json!({}))
        .await
        .unwrap();
    assert!(info.get("version").is_none_or(Value::is_null), "{info}");
    assert_eq!(info["installedVersions"], json!([]));
}
