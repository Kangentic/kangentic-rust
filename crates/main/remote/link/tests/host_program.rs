//! The host program over a system in memory. The original starts itself as it loads, so no recording holds it:
//! the texts, codes and orders here are the ones in `host-main.ts`.
#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

mod support;

use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_remote_link::Later;
use kangentic_remote_link::connection::{Clock, Connection};
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::helper::helper_server::{
    CoreEvents, HelperOutside, HelperServerOptions, PtyCore,
};
use kangentic_remote_link::helper::host_files::HostFiles;
use kangentic_remote_link::helper::host_program::{
    EndSignal, HostExit, HostProgram, HostSocket, HostSystem, PanicRecord,
};
use kangentic_remote_link::link::RendererPort;
use kangentic_remote_link::link::remote_link::{
    Answer, RemoteLink, RemoteLinkIdentity, RemoteLinkOptions, RemoteLinkState,
};
use kangentic_remote_link::protocol::messages::{HelperMethod, PtyCommand};
use serde_json::{Value, json};
use support::programs::FakePrograms;
use support::wire::wire;
use support::{MemoryFiles, type_exit_steps};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream, duplex};
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, sleep};

const RUN: &str = "/home/dev/.kangentic/host/run";
const LOG: &str = "/home/dev/.kangentic/host/run/daemon.log";
const LAST_EXIT: &str = "/home/dev/.kangentic/host/run/last-exit.json";
/// The time every fake disk starts at.
const START: &str = "1970-01-01T00:16:40.000Z";

fn failure(code: &str, message: &str) -> RemoteError {
    RemoteError::new(message).with_code(code)
}

/// A system that notes what it is asked. A call whose name is in `failing` fails.
struct FakeSystem {
    disk: MemoryFiles,
    calls: Mutex<Vec<String>>,
    failing: Mutex<IndexMap<&'static str, RemoteError>>,
    connections: Mutex<Option<mpsc::Sender<Connection>>>,
    signal: Mutex<Option<oneshot::Receiver<EndSignal>>>,
    panic_record: Mutex<Option<PanicRecord>>,
    /// What each dial of the relay finds. Past them, nobody listens.
    dials: Mutex<VecDeque<Result<DuplexStream, RemoteError>>>,
}

impl FakeSystem {
    fn new() -> (Arc<Self>, oneshot::Sender<EndSignal>) {
        let (sender, signal) = oneshot::channel();
        let system = Self {
            disk: MemoryFiles::new(),
            calls: Mutex::default(),
            failing: Mutex::default(),
            connections: Mutex::default(),
            signal: Mutex::new(Some(signal)),
            panic_record: Mutex::default(),
            dials: Mutex::default(),
        };
        (Arc::new(system), sender)
    }

    fn fail(&self, call: &'static str, error: RemoteError) {
        self.failing.lock().unwrap().insert(call, error);
    }

    fn called(&self, call: &'static str, what: &str) -> Result<(), RemoteError> {
        self.calls.lock().unwrap().push(format!("{call} {what}"));
        self.failing
            .lock()
            .unwrap()
            .get(call)
            .cloned()
            .map_or(Ok(()), Err)
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn last_exit(&self) -> Option<Value> {
        let text = self.disk.text(LAST_EXIT)?;
        Some(serde_json::from_str(&text).unwrap())
    }
}

impl HostSystem for FakeSystem {
    fn make_own_folder(&self, path: &str) -> Result<(), RemoteError> {
        self.called("own", path)?;
        self.disk.make_folders(path)
    }

    fn append(&self, path: &str, text: &str) -> Result<(), RemoteError> {
        if let Some(error) = self.failing.lock().unwrap().get("append") {
            return Err(error.clone());
        }
        let before = self.disk.text(path).unwrap_or_default();
        self.disk.write_text(path, &(before + text));
        Ok(())
    }

    fn enter_folder(&self, path: &str) -> Result<(), RemoteError> {
        self.called("enter", path)
    }

    fn user_id(&self) -> u32 {
        1000
    }

    fn take_lock(&self, name: &str) -> Result<(), RemoteError> {
        self.called("lock", name)
    }

    fn listen(&self, name: &str) -> Result<mpsc::Receiver<Connection>, RemoteError> {
        let stale = self.disk.text(&format!("{RUN}/{name}"));
        self.called("listen", &format!("{name}, was there: {}", stale.is_some()))?;
        self.disk.write_text(&format!("{RUN}/{name}"), "");
        let (sender, receiver) = mpsc::channel(4);
        *self.connections.lock().unwrap() = Some(sender);
        Ok(receiver)
    }

    fn connect(&self, name: &str) -> Later<Result<Box<dyn HostSocket>, RemoteError>> {
        let found = self.called("connect", name).and_then(|()| {
            match self.dials.lock().unwrap().pop_front() {
                Some(found) => found.map(|socket| Box::new(socket) as Box<dyn HostSocket>),
                None => Err(failure("ENOENT", "connect ENOENT s")),
            }
        });
        Box::pin(async move { found })
    }

    fn start_detached(&self, program: &str, args: &[String]) -> Result<(), RemoteError> {
        self.called("start", &format!("{program} {}", args.join(" ")))
    }

    fn next_signal(&self) -> Result<Later<EndSignal>, RemoteError> {
        let signal = self.signal.lock().unwrap().take().unwrap();
        Ok(Box::pin(async move {
            match signal.await {
                Ok(signal) => signal,
                Err(_) => std::future::pending().await,
            }
        }))
    }

    fn when_it_panics(&self, record: PanicRecord, code: i32) {
        assert_eq!(code, 70);
        *self.panic_record.lock().unwrap() = Some(record);
    }
}

/// A core with no terminals.
struct NoTerminals;

impl PtyCore for NoTerminals {
    fn handle_command(&self, _command: PtyCommand) {}

    fn handle_request(&self, _method: &str, _params: Value) -> Later<Answer> {
        Box::pin(async { Ok(None) })
    }

    fn attach_renderer_port(&self, _renderer_id: u64, _port: Arc<dyn RendererPort>) {}

    fn sessions_in_alt_screen(&self) -> HashSet<String> {
        HashSet::new()
    }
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

fn program(system: &Arc<FakeSystem>, args: &[&str]) -> HostProgram {
    HostProgram {
        program: ["node/bin/node", "app/host.js"]
            .map(|file| format!("/home/dev/.kangentic/host/2.0.0/{file}"))
            .to_vec(),
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        home_directory: "/home/dev".to_owned(),
        current_folder: "/srv".to_owned(),
        system: Arc::<FakeSystem>::clone(system),
    }
}

type MakeCore = fn(CoreEvents) -> Arc<dyn PtyCore>;

#[expect(clippy::panic, reason = "a test fails by panicking")]
fn no_daemon() -> (HelperServerOptions, MakeCore) {
    panic!("only a daemon needs a helper")
}

async fn daemon(system: &Arc<FakeSystem>) -> HostExit {
    let make = || {
        let outside = HelperOutside {
            files: Arc::new(system.disk.clone()),
            programs: Arc::new(FakePrograms::default()),
            write_exit_steps: Arc::new(type_exit_steps),
            fish_start_args: Vec::new(),
        };
        let clock = clock_of(&system.disk);
        let options = HelperServerOptions::new("/home/dev", IndexMap::new(), 4242, clock, outside);
        (options, (|_| Arc::new(NoTerminals)) as MakeCore)
    };
    let nothing = tokio::io::empty();
    program(system, &["daemon"])
        .run(nothing, tokio::io::sink(), make)
        .await
}

fn silent(code: i32) -> HostExit {
    HostExit {
        code,
        complaint: None,
    }
}

#[tokio::test(start_paused = true)]
async fn a_daemon_serves_its_folder_until_it_retires() {
    let (system, _signal) = FakeSystem::new();
    system
        .disk
        .write_text(&format!("{RUN}/s"), "left by the last one");
    let running = tokio::spawn({
        let system = Arc::clone(&system);
        async move { daemon(&system).await }
    });
    sleep(Duration::from_millis(5)).await;
    assert_eq!(
        system.calls(),
        [
            format!("own {RUN}"),
            "lock kangentic-host-lock-1000-4333e23a652e25d4".to_owned(),
            format!("enter {RUN}"),
            "listen s, was there: false".to_owned(),
        ]
    );
    assert_eq!(system.disk.facts(&format!("{RUN}/s")).unwrap().mode, 0o600);
    assert_eq!(
        system.disk.text(LOG).unwrap(),
        format!("{START} [4242] listening in {RUN}\n")
    );

    let connections = system.connections.lock().unwrap().clone().unwrap();
    let identity = RemoteLinkIdentity {
        install_id: "install-a".to_owned(),
        boot_id: "boot-1".to_owned(),
        label: "a test computer".to_owned(),
    };
    let connect = Arc::new(move || {
        let (link_side, host_side, _cut) = wire();
        connections.try_send(host_side).unwrap();
        Box::pin(async move { Ok(link_side) }) as Later<Result<Connection, RemoteError>>
    });
    let options = RemoteLinkOptions::new(identity, connect, clock_of(&system.disk));
    let link = RemoteLink::new(options, Arc::new(|_| {}));
    link.start();
    sleep(Duration::from_millis(20)).await;
    assert_eq!(link.state(), RemoteLinkState::Connected);
    let info = link.request_helper(HelperMethod::ProgramInfo, json!({}), None);
    assert_eq!(info.await.unwrap().unwrap()["version"], "2.0.0");
    let retire = link.request_helper(
        HelperMethod::RetireIfIdle,
        json!({ "daemonPid": 4242 }),
        None,
    );
    retire.await.unwrap();
    assert_eq!(running.await.unwrap(), silent(0));
    let end = system.last_exit().unwrap();
    let keys: Vec<&String> = end.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["reason", "pid", "at", "startedAt"]);
    assert_eq!(
        (&end["reason"], &end["startedAt"]),
        (&json!("retired"), &json!(START))
    );
    assert!(
        system
            .disk
            .text(LOG)
            .unwrap()
            .ends_with("[4242] exit: retired \n")
    );
}

#[tokio::test(start_paused = true)]
async fn a_second_daemon_leaves_the_folder_to_the_first() {
    let (system, _signal) = FakeSystem::new();
    system.fail("lock", failure("EADDRINUSE", "taken"));
    assert_eq!(daemon(&system).await, silent(0));
    assert_eq!(
        system.disk.text(LOG).unwrap(),
        format!("{START} [4242] start lock not taken: EADDRINUSE\n")
    );
    assert_eq!(system.last_exit(), None);
    assert_eq!(system.calls().len(), 2);

    // A log that cannot be written is an error nobody catches there.
    let (system, _signal) = FakeSystem::new();
    system.fail("lock", failure("EADDRINUSE", "taken"));
    system.fail("append", failure("ENOSPC", "no space"));
    assert_eq!(daemon(&system).await, silent(70));
    let end = system.last_exit().unwrap();
    assert_eq!(
        (&end["reason"], &end["detail"]),
        (&json!("uncaughtException"), &json!("Error: no space"))
    );
}

#[tokio::test(start_paused = true)]
async fn a_folder_in_the_place_of_the_socket_is_left_alone() {
    let (system, _signal) = FakeSystem::new();
    let kept = format!("{RUN}/s/kept");
    system.disk.write_text(&kept, "not ours");
    let ended = tokio::time::timeout(Duration::from_secs(5), daemon(&system)).await;
    assert_eq!(ended.unwrap(), silent(70));
    assert_eq!(system.disk.text(&kept).unwrap(), "not ours");
    assert_eq!(system.last_exit().unwrap()["reason"], "uncaughtException");
}

#[tokio::test(start_paused = true)]
async fn a_daemon_writes_down_why_it_ends() {
    let (system, signal) = FakeSystem::new();
    signal.send(EndSignal::Terminate).unwrap();
    assert_eq!(daemon(&system).await, silent(143));
    assert_eq!(system.last_exit().unwrap()["reason"], "SIGTERM");

    let (system, _signal) = FakeSystem::new();
    let refused = failure("EACCES", "listen EACCES: permission denied s");
    system.fail("listen", refused);
    assert_eq!(daemon(&system).await, silent(71));
    let end = system.last_exit().unwrap();
    assert_eq!(end["reason"], "listen failed");
    assert_eq!(end["detail"], "EACCES listen EACCES: permission denied s");

    let (system, _signal) = FakeSystem::new();
    system.fail("enter", failure("ENOENT", "no folder"));
    assert_eq!(daemon(&system).await, silent(70));
    let end = system.last_exit().unwrap();
    assert_eq!(
        (&end["reason"], &end["detail"]),
        (&json!("uncaughtException"), &json!("Error: no folder"))
    );

    let (system, _signal) = FakeSystem::new();
    system.fail("append", failure("ENOSPC", "disk full"));
    assert_eq!(daemon(&system).await, silent(70));
    assert_eq!(system.last_exit().unwrap()["detail"], "Error: disk full");

    let record = system.panic_record.lock().unwrap().take().unwrap();
    record("a panic\n   at its place");
    assert_eq!(
        system.last_exit().unwrap()["detail"],
        "a panic\n   at its place"
    );
}

#[tokio::test(start_paused = true)]
async fn a_relay_starts_the_daemon_once_and_carries_both_ways() {
    let (system, _signal) = FakeSystem::new();
    let (socket, mut host) = duplex(64);
    let refused = failure("ECONNREFUSED", "connect ECONNREFUSED s");
    system
        .dials
        .lock()
        .unwrap()
        .extend([Err(refused), Err(failure("ENOENT", "none")), Ok(socket)]);
    let (mut ssh_in, input) = duplex(64);
    let (output, mut ssh_out) = duplex(64);
    let relay = tokio::spawn({
        let relay = program(&system, &["relay", "--dir", "../srv/./run"]);
        async move { relay.run(input, output, no_daemon).await }
    });
    ssh_in.write_all(b"a key").await.unwrap();
    let mut heard = [0; 5];
    host.read_exact(&mut heard).await.unwrap();
    assert_eq!(&heard, b"a key");
    host.write_all(b"shown").await.unwrap();
    ssh_out.read_exact(&mut heard).await.unwrap();
    assert_eq!(&heard, b"shown");
    // `ssh` is gone. The daemon hears that, says its last and closes.
    drop(ssh_in);
    assert_eq!(host.read(&mut heard).await.unwrap(), 0);
    host.write_all(b"bye").await.unwrap();
    drop(host);
    let mut last = Vec::new();
    ssh_out.read_to_end(&mut last).await.unwrap();
    assert_eq!(last, b"bye");
    assert_eq!(relay.await.unwrap(), silent(0));
    let dial = ["enter /srv/run", "connect s"];
    let start = "start /home/dev/.kangentic/host/2.0.0/node/bin/node \
        /home/dev/.kangentic/host/2.0.0/app/host.js daemon --dir /srv/run";
    assert_eq!(
        system.calls(),
        [&["own /srv/run"], &dial[..], &[start], &dial, &dial].concat()
    );
}

#[tokio::test(start_paused = true)]
async fn a_relay_gives_up_on_a_daemon_that_never_listens() {
    let (system, _signal) = FakeSystem::new();
    let relay = program(&system, &["relay"]);
    let before = Instant::now();
    let ended = relay
        .run(tokio::io::empty(), tokio::io::sink(), no_daemon)
        .await;
    let complaint = "the Kangentic helper did not start within 8 s (see /home/dev/.kangentic/host/run/daemon.log)";
    assert_eq!(
        ended,
        HostExit {
            code: 1,
            complaint: Some(complaint.to_owned())
        }
    );
    assert_eq!(before.elapsed().as_secs(), 8);
    let starts = system
        .calls()
        .iter()
        .filter(|call| call.starts_with("start"))
        .count();
    assert_eq!(starts, 1);

    let (system, _signal) = FakeSystem::new();
    system.fail("connect", failure("EACCES", "connect EACCES s"));
    let relay = program(&system, &["relay"]);
    let ended = relay
        .run(tokio::io::empty(), tokio::io::sink(), no_daemon)
        .await;
    assert_eq!(ended.complaint.as_deref(), Some("connect EACCES s"));
    assert_eq!(system.calls().len(), 3, "no other error starts a daemon");
}

#[tokio::test]
async fn any_other_command_says_how_to_use_it() {
    let (system, _signal) = FakeSystem::new();
    for args in [&[][..], &["install"]] {
        let ended = program(&system, args)
            .run(tokio::io::empty(), tokio::io::sink(), no_daemon)
            .await;
        assert_eq!(ended.code, 2);
        assert_eq!(
            ended.complaint.as_deref(),
            Some("usage: node host.js daemon|relay [--dir <folder>]")
        );
    }
    assert_eq!(system.calls(), [""; 0]);
}
