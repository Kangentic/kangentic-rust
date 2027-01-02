//! Terminals on an SSH host, over a connection in memory: once with the whole host around them, and once with a
//! made-up core on the other side, which shows what it is told.

use std::collections::HashSet;
use std::future::ready;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use bytes::Bytes;
use kangentic_remote_hosts::hosting::host_routes::ROUTES;
use kangentic_remote_link::Later;
use kangentic_remote_link::connection::{Clock, Connect, Connection, StreamEvent};
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::helper::helper_server::{
    CoreEvents, HelperOutside, HelperServer, HelperServerOptions, PtyCore,
};
use kangentic_remote_link::helper::host_files::Disk;
use kangentic_remote_link::link::link_hub::LinkHub;
use kangentic_remote_link::link::remote_link::{RemoteLinkIdentity, RemoteLinkOptions};
use kangentic_remote_link::link::{PortInput, RendererPort};
use kangentic_remote_link::protocol::messages::PtyEvent;
use kangentic_remote_link::protocol::resume_endpoint::LinkStream;
use serde_json::json;
use tempfile::TempDir;
use tokio::sync::mpsc;
use tokio::time::advance;

use super::remote_screens::RemoteScreens;
use super::tests::*;
use super::*;
use crate::core::tests::parts_with;
use crate::core::windows::TerminalSnapshot;
use crate::test_log::Log;

/// Far more than a test writes between two reads.
const ROOM: usize = 1 << 16;

struct End {
    this: mpsc::Sender<StreamEvent>,
    peer: mpsc::Sender<StreamEvent>,
}

impl LinkStream for End {
    fn write(&mut self, bytes: Bytes) {
        // An end nobody reads any more takes nothing.
        let _ = self.peer.try_send(StreamEvent::Data(bytes));
    }

    fn queued_bytes(&self) -> usize {
        0
    }

    fn end(&mut self, _destroy_after: Duration) {
        let _ = self.peer.try_send(StreamEvent::Ended);
    }

    fn destroy(&mut self) {
        let _ = self.this.try_send(StreamEvent::Closed);
        let _ = self.peer.try_send(StreamEvent::Closed);
    }
}

fn wire() -> (Connection, Connection) {
    let (to_near, near) = mpsc::channel(ROOM);
    let (to_far, far) = mpsc::channel(ROOM);
    let end = |this: &mpsc::Sender<StreamEvent>, peer: &mpsc::Sender<StreamEvent>| {
        Box::new(End {
            this: this.clone(),
            peer: peer.clone(),
        })
    };
    let connection = |output, input| Connection { output, input };
    (
        connection(end(&to_near, &to_far), near),
        connection(end(&to_far, &to_near), far),
    )
}

/// The program on an SSH host with this core. It is asked for nothing that is on a disk.
fn host_with(home: &TempDir, make_core: impl FnOnce(CoreEvents) -> Arc<dyn PtyCore>) -> Connect {
    let outside = HelperOutside {
        files: Arc::new(Disk),
        programs: Arc::new(NoPrograms),
        write_exit_steps: Arc::new(|_, _| {}),
        fish_start_args: Vec::new(),
    };
    let home = home.path().to_str().unwrap();
    let clock: Clock = system_clock();
    let options = HelperServerOptions::new(home, Default::default(), 4242, clock, outside);
    let server = HelperServer::new(options, make_core);
    Arc::new(move || {
        let (near, far) = wire();
        server.accept(far);
        Box::pin(ready(Ok(near)))
    })
}

/// The app with a host that runs an [`Echo`] in a core like the one here.
async fn started_with_a_host(home: &TempDir) -> Rig {
    let flooded = Arc::<AtomicU64>::default();
    let programs = Programs {
        flooded: Arc::clone(&flooded),
    };
    let connect = host_with(home, |tell| {
        let emit: EmitEvent = Arc::new(move |event| tell(PtyEvent::from(&event)));
        let core = PtyHostCore::start(move || parts_with(emit, None, Box::new(programs)));
        Arc::new(core.unwrap())
    });
    started_over(connect, flooded).await
}

/// The app with a host it connects to like this, and a session there.
async fn started_over(connect: Connect, flooded: Arc<AtomicU64>) -> Rig {
    let mut rig = start_with(Arc::new(move |_| Arc::clone(&connect)), flooded);
    rig.init();
    assert_eq!(rig.next().await, FromHost::Ready);
    let connection = json!({
        "sshPath": "ssh", "args": ["host"], "remoteCommand": "helper", "installId": "install", "label": "this",
    });
    let added = json!({ "op": "addHost", "hostId": "host", "connection": connection });
    rig.ask("remote", added).await.unwrap();
    let mut params = spawn_params("echo");
    params["hostId"] = "host".into();
    let answer = rig.ask("spawn", params).await.unwrap().unwrap();
    assert_eq!(answer["ok"], true, "{answer}");
    rig
}

#[tokio::test]
async fn a_window_shows_a_terminal_of_a_host_as_it_shows_one_of_this_computer() {
    let home = tempfile::tempdir().unwrap();
    let mut rig = started_with_a_host(&home).await;
    two_windows_type_and_read(&mut rig).await;
    assert_eq!(snapshot(&rig.window().await).await.place, None);
}

#[tokio::test]
async fn a_window_that_does_not_read_holds_up_a_program_on_a_host() {
    let home = tempfile::tempdir().unwrap();
    let rig = started_with_a_host(&home).await;
    a_flood_waits_for_its_window(&rig).await;
}

/// A core on a host. It keeps what it is told, and answers a scrollback on the port.
#[derive(Default)]
struct FarCore {
    told: Mutex<Vec<Value>>,
    port: Mutex<Option<Arc<dyn RendererPort>>>,
    fails: AtomicBool,
    /// It says that it sent the screen, and did not.
    loses: AtomicBool,
    /// It has no port to send a screen on, so the answer has it.
    answers_itself: AtomicBool,
    /// It answers the question with an error.
    refuses: AtomicBool,
}

impl FarCore {
    fn print(&self, data: &str) {
        self.post(json!({ "type": "data", "sessionId": "session-1", "data": data }));
    }

    fn post(&self, message: Value) {
        let port = lock(&self.port).clone().unwrap();
        port.post_message(serde_json::from_value(message).unwrap());
    }

    fn told(&self) -> Vec<Value> {
        std::mem::take(&mut lock(&self.told))
    }
}

struct FarEnd(Arc<FarCore>);

impl PtyCore for FarEnd {
    fn handle_command(&self, command: PtyCommand) {
        lock(&self.0.told).push(command.into());
    }

    fn handle_request(&self, method: &str, params: Value) -> Later<Answer> {
        if method == "spawn" {
            return Box::pin(ready(Ok(Some(
                json!({ "ok": true, "pid": 7, "previousScrollback": "" }),
            ))));
        }
        assert_eq!(method, "getScrollbackForRenderer");
        lock(&self.0.told).push("a question".into());
        if self.0.refuses.load(Ordering::SeqCst) {
            let refusal = RemoteError::named("Error", "the host has no screen to give");
            return Box::pin(ready(Err(refusal)));
        }
        if self.0.answers_itself.load(Ordering::SeqCst) {
            let answer = json!({ "sentToPort": false, "data": "in the answer", "isCut": true });
            return Box::pin(ready(Ok(Some(answer))));
        }
        if self.0.loses.load(Ordering::SeqCst) {
            return Box::pin(ready(Ok(Some(json!({ "sentToPort": true })))));
        }
        self.0.post(if self.0.fails.load(Ordering::SeqCst) {
            json!({ "type": "scrollbackFailed", "requestId": params["requestId"], "message": "no screen" })
        } else {
            let is_whole = params["whole"] == true;
            json!({
                "type": "scrollback", "requestId": params["requestId"],
                "data": if is_whole { "all and the screen" } else { "the screen" }, "isCut": !is_whole,
            })
        });
        Box::pin(ready(Ok(Some(json!({ "sentToPort": true })))))
    }

    fn attach_renderer_port(&self, _renderer_id: u64, port: Arc<dyn RendererPort>) {
        let core = Arc::clone(&self.0);
        port.listen(Box::new(move |input| {
            if let PortInput::Message(message) = input {
                lock(&core.told).push(message.into());
            }
        }));
        *lock(&self.0.port) = Some(port);
    }

    fn sessions_in_alt_screen(&self) -> HashSet<String> {
        HashSet::new()
    }
}

/// One session on a host, and what shows it here.
struct Far {
    core: Arc<FarCore>,
    hub: LinkHub,
    screens: Arc<RemoteScreens>,
    _claim: Claim,
    _folders: [TempDir; 2],
}

async fn pass() {
    sleep(Duration::from_millis(5)).await;
}

async fn far() -> Far {
    let folders = [(); 2].map(|()| tempfile::tempdir().unwrap());
    let claim = claim(&RunGuard::new(folders[0].path()).unwrap(), Role::Terminals).unwrap();
    let core = Arc::<FarCore>::default();
    let far_end = FarEnd(Arc::clone(&core));
    let connect = host_with(&folders[1], |_| Arc::new(far_end));
    let hub = LinkHub::new(ROUTES, Arc::new(|_| {}));
    let screens = RemoteScreens::new(hub.clone(), claim.terminals());
    let identity = RemoteLinkIdentity {
        install_id: "install".to_owned(),
        boot_id: "boot".to_owned(),
        label: "this".to_owned(),
    };
    let options = RemoteLinkOptions::new(identity, connect, system_clock());
    hub.add_host("host", options, &[]);
    let mut params = spawn_params("echo");
    params["hostId"] = "host".into();
    hub.request("spawn", params, None).await.unwrap();
    pass().await;
    core.told();
    Far {
        core,
        hub,
        screens,
        _claim: claim,
        _folders: folders,
    }
}

impl Far {
    async fn ask(&self) -> Result<TerminalSnapshot, Failure> {
        self.screens.snapshot(&end_of("session-1")).unwrap().await
    }
}

/// The question of a window that opens.
fn end_of(session_id: &str) -> SnapshotOf {
    SnapshotOf {
        session_id: session_id.to_owned(),
        settle: false,
        whole: false,
    }
}

fn shown(session_ids: &[&str]) -> Value {
    json!({ "type": "setRendererFocus", "rendererId": 1, "sessionIds": session_ids })
}

fn drawn(units: u32) -> Value {
    json!({ "type": "ack", "sessionId": "session-1", "bytes": units })
}

#[tokio::test(start_paused = true)]
async fn a_host_hears_what_is_shown_before_it_is_asked_and_what_was_drawn_after() {
    let far = far().await;
    let first = far.ask().await.unwrap();
    assert_eq!(
        (first.data.as_str(), first.place.unwrap().offset),
        ("the screen", 0)
    );
    assert_eq!(
        far.core.told(),
        [shown(&["session-1"]), "a question".into()]
    );

    // Four bytes, and two units of UTF-16.
    far.core.print("\u{1f600}");
    pass().await;
    assert_eq!(far.core.told(), [drawn(2)]);
    let second = far.ask().await.unwrap().place.unwrap();
    assert_eq!(
        (second.terminal, second.offset),
        (first.place.unwrap().terminal, 4)
    );
    assert_eq!(far.core.told(), ["a question"]);
    assert!(far.screens.snapshot(&end_of("of-this-computer")).is_none());
}

#[tokio::test(start_paused = true)]
async fn a_host_gives_the_end_of_a_long_output_first_and_all_of_it_when_it_is_asked() {
    let far = far().await;
    let end = far.ask().await.unwrap();
    assert_eq!((end.data.as_str(), end.is_cut), ("the screen", true));
    let asked = SnapshotOf {
        whole: true,
        ..end_of("session-1")
    };
    let whole = far.screens.snapshot(&asked).unwrap().await.unwrap();
    assert_eq!(
        (whole.data.as_str(), whole.is_cut),
        ("all and the screen", false)
    );
}

#[tokio::test(start_paused = true)]
async fn a_screen_that_comes_in_the_answer_can_be_joined_too() {
    let far = far().await;
    far.core.answers_itself.store(true, Ordering::SeqCst);
    far.ask().await.unwrap();
    far.core.print("four");
    pass().await;
    let taken = far.ask().await.unwrap();
    assert_eq!(
        (taken.data.as_str(), taken.place.unwrap().offset),
        ("in the answer", 4)
    );
    assert!(taken.is_cut, "the rest can be asked for");
}

#[tokio::test(start_paused = true)]
async fn a_terminal_nobody_reads_is_hidden_after_a_while() {
    let far = far().await;
    let first = far.ask().await.unwrap().place.unwrap();
    far.core.told();
    advance(Duration::from_secs(31)).await;
    far.core.print("x");
    pass().await;
    assert_eq!(far.core.told(), [drawn(1), shown(&[])]);
    let again = far.ask().await.unwrap().place.unwrap();
    assert_ne!(again.terminal, first.terminal);
    assert_eq!(
        far.core.told(),
        [shown(&["session-1"]), "a question".into()]
    );
}

#[tokio::test(start_paused = true)]
async fn a_replay_that_does_not_arrive_is_told_as_lost() {
    let far = far().await;
    far.core.loses.store(true, Ordering::SeqCst);
    let lost = far.ask().await.unwrap_err().message;
    assert_eq!(
        lost,
        "The host sent the terminal replay, and it did not arrive."
    );
}

/// The whole app with a made-up core on the host.
async fn started_with_a_far_core(home: &TempDir) -> (Rig, Arc<FarCore>) {
    let core = Arc::<FarCore>::default();
    let far_end = FarEnd(Arc::clone(&core));
    let connect = host_with(home, |_| Arc::new(far_end));
    (started_over(connect, Arc::default()).await, core)
}

fn typed(data: &str) -> Value {
    json!({ "type": "enqueueWrite", "ptyId": 1, "data": data, "origin": "system" })
}

#[tokio::test]
async fn what_the_apps_windows_show_is_not_told_to_a_host() {
    let home = tempfile::tempdir().unwrap();
    let (rig, core) = started_with_a_far_core(&home).await;
    core.told();
    rig.command(shown(&["session-1"]));
    rig.command(json!({ "type": "forgetRenderer", "rendererId": 1 }));
    rig.command(typed("hello"));
    let told = soon(async {
        loop {
            let told = core.told();
            if !told.is_empty() {
                return told;
            }
            pass().await;
        }
    })
    .await;
    assert_eq!(told, [typed("hello")]);
}

#[tokio::test]
async fn a_command_too_large_for_the_way_to_a_host_ends_this_one() {
    let home = tempfile::tempdir().unwrap();
    let (rig, _core) = started_with_a_far_core(&home).await;
    rig.command(typed(&"x".repeat(300 * 1024)));
    let (end, _, stderr) = rig.ended().await;
    assert_eq!(end, HostEnd::Crashed);
    assert!(stderr.contains("FrameTooLargeError"), "{stderr}");
}

#[tokio::test(start_paused = true)]
async fn a_replay_that_fails_or_whose_session_is_over_leaves_nothing_behind() {
    let far = far().await;
    far.core.fails.store(true, Ordering::SeqCst);
    assert_eq!(far.ask().await.unwrap_err().message, "no screen");
    let first = far.screens.snapshot(&end_of("session-1")).unwrap();
    assert_eq!(first.await.unwrap_err().message, "no screen");
    far.core.fails.store(false, Ordering::SeqCst);
    let before = far.ask().await.unwrap().place.unwrap();
    // Its program ended, so a window can still join. Then the session goes too.
    far.screens.session_ended("session-1");
    assert_eq!(far.ask().await.unwrap().place, Some(before));
    let remove = json!({ "type": "removeSession", "sessionId": "session-1" });
    far.hub
        .post(&serde_json::from_value(remove).unwrap())
        .unwrap();
    far.screens.session_ended("session-1");
    assert!(far.screens.snapshot(&end_of("session-1")).is_none());
    let mut params = spawn_params("echo");
    params["hostId"] = "host".into();
    far.hub.request("spawn", params, None).await.unwrap();
    // No window has asked for the new one, and the host still sends it. That holds nothing up.
    far.core.told();
    far.core.print("late");
    pass().await;
    assert_eq!(far.core.told(), [drawn(4)]);
    let after = far.ask().await.unwrap().place.unwrap();
    assert_ne!(before.terminal, after.terminal);
}

#[tokio::test(start_paused = true)]
async fn a_replay_that_the_host_refuses_is_told_with_its_words() {
    let far = far().await;
    far.core.refuses.store(true, Ordering::SeqCst);
    let refused = far.ask().await.unwrap_err().message;
    assert_eq!(refused, "the host has no screen to give");
    far.core.refuses.store(false, Ordering::SeqCst);
    assert_eq!(far.ask().await.unwrap().data, "the screen");
}

#[tokio::test(start_paused = true)]
async fn nothing_is_told_to_a_host_once_its_screens_are_gone() {
    let far = far().await;
    far.ask().await.unwrap();
    far.core.told();
    drop(far.screens);
    far.core.print("x");
    pass().await;
    assert_eq!(far.core.told(), Vec::<Value>::new());
}

#[tokio::test(start_paused = true)]
async fn a_host_that_does_not_hear_what_is_shown_is_noted() {
    let far = far().await;
    // Each name fits a message of the link by itself. The two together do not.
    let names = ["a".repeat(150 * 1024), "b".repeat(150 * 1024)];
    for (pty_id, name) in [2, 3].into_iter().zip(&names) {
        let mut params = spawn_params("echo");
        params["hostId"] = "host".into();
        params["ptyId"] = pty_id.into();
        params["sessionId"] = name.as_str().into();
        far.hub.request("spawn", params, None).await.unwrap();
    }
    let log = Log::default();
    let _guard = log.hear();
    let unheard = "a host did not hear which terminals are shown";
    let _first = far.screens.snapshot(&end_of(&names[0])).unwrap();
    assert_eq!(log.about(unheard).len(), 0);
    let _second = far.screens.snapshot(&end_of(&names[1])).unwrap();
    assert_eq!(log.about(unheard).len(), 1);
}
