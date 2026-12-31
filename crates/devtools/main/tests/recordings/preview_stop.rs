//! The behavior cases of `tests/unit/worktree-preview-stop.test.ts`, with a launcher that is a task here and a
//! process there. No process is started or asked for.

use std::collections::BTreeMap;
use std::fs;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{Files, SystemFiles};
use kangentic_agent_common::process::{
    Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions,
};
use kangentic_devtools::preview::stop::{
    PreviewStopBounds, PreviewStopResult, PreviewStops, ProcessListing,
};
use kangentic_devtools::scroll_latency::HostError;
use kangentic_pty_host::protocol::HostProcessInfo;
use serde_json::{Value, json};
use tokio::time::sleep;

use crate::fakes::{Log, Virtual, memory};
use crate::memory::MemoryFiles;

const WORKTREE: &str = "/worktree";
const DEV: u32 = 100;
const OWN: u32 = 1;
const PARENT: u32 = 2;
const SHELL: u32 = 200;
const LATE_CHILD: u32 = 201;
const STRANGER: u32 = 202;

/// Which processes live.
#[derive(Default)]
struct Alive(Mutex<Vec<u32>>);

impl Alive {
    fn has(&self, pid: u32) -> bool {
        self.0.lock().unwrap().contains(&pid)
    }

    fn end(&self, pid: u32) {
        self.0.lock().unwrap().retain(|alive| *alive != pid);
    }
}

impl Processes for Alive {
    fn spawn(&self, _: &str, _: &[String], _: &SpawnOptions) -> Child {
        panic!("nothing is started here")
    }

    fn signal(&self, target: SignalTarget, signal: Option<Signal>) -> Result<(), SignalError> {
        let SignalTarget::Process(pid) = target else {
            panic!("a group is never asked for")
        };
        // Only whether it is there. A stop ends nothing.
        assert_eq!(signal, None);
        match self.has(pid) {
            true => Ok(()),
            false => Err(SignalError::NoSuchProcess),
        }
    }
}

/// How a launcher takes a stop.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// Says so, and exits after this many milliseconds.
    Stops(u64),
    /// Never answers.
    Deaf,
    /// Says so, and stays.
    Hangs,
    /// Exits after this many milliseconds, asked or not.
    Exits(u64),
}

type Listing = dyn Fn(bool, i64) -> Result<Vec<HostProcessInfo>, HostError> + Send + Sync;

/// A list of processes made from whether the launcher lives and how long it has been gone.
struct Scripted {
    alive: Arc<Alive>,
    clock: Virtual,
    gone_at: Mutex<Option<i64>>,
    calls: Mutex<usize>,
    rows: Box<Listing>,
}

#[async_trait]
impl ProcessListing for Scripted {
    async fn list(&self) -> Result<Vec<HostProcessInfo>, HostError> {
        *self.calls.lock().unwrap() += 1;
        if self.alive.has(DEV) {
            return (self.rows)(true, 0);
        }
        let now = self.clock.since_start();
        let gone_at = *self.gone_at.lock().unwrap().get_or_insert(now);
        (self.rows)(false, now - gone_at)
    }
}

struct Rig {
    files: Arc<MemoryFiles>,
    alive: Arc<Alive>,
    clock: Virtual,
    stops: PreviewStops,
    listing: Option<Arc<Scripted>>,
}

fn file(worktree: &str, port: u32, ending: &str) -> String {
    format!("{worktree}/.kangentic/preview-{port}.{ending}")
}

fn rig() -> Rig {
    let files = memory(&BTreeMap::new());
    let alive = Arc::new(Alive(Mutex::new(vec![OWN, PARENT])));
    let clock = Virtual::new();
    let stops = PreviewStops {
        files: Arc::clone(&files) as Arc<dyn Files>,
        processes: Arc::clone(&alive) as Arc<dyn Processes>,
        clock: Arc::new(clock),
        platform: Platform::Linux,
        own_pid: OWN,
        parent_pid: Some(PARENT),
        listing: None,
        bounds: PreviewStopBounds::default(),
    };
    Rig {
        files,
        alive,
        clock,
        stops,
        listing: None,
    }
}

impl Rig {
    /// The side of the launcher.
    fn launch(self, worktree: &str, port: u32, pid: u32, mode: Mode) -> Self {
        let own_file = file(worktree, port, "pid");
        self.files
            .write(&own_file, format!("{pid}\n").as_bytes())
            .unwrap();
        self.alive.0.lock().unwrap().push(pid);
        let (files, alive) = (Arc::clone(&self.files), Arc::clone(&self.alive));
        let (stop, marker) = (
            file(worktree, port, "stop"),
            file(worktree, port, "stopping"),
        );
        tokio::spawn(async move {
            let exits_after = match mode {
                Mode::Deaf => return,
                Mode::Exits(delay) => delay,
                Mode::Stops(_) | Mode::Hangs => {
                    while !files.exists(&stop) {
                        sleep(Duration::from_millis(50)).await;
                    }
                    files.write(&marker, b"").unwrap();
                    let Mode::Stops(delay) = mode else { return };
                    delay
                }
            };
            sleep(Duration::from_millis(exits_after)).await;
            let _ = files.remove_file(&marker);
            files.remove_file(&own_file).unwrap();
            alive.end(pid);
        });
        self
    }

    fn within(mut self, acknowledge_ms: i64, stop_ms: i64) -> Self {
        self.stops.bounds.acknowledge_ms = acknowledge_ms;
        self.stops.bounds.stop_ms = stop_ms;
        self
    }

    fn listing(
        self,
        rows: impl Fn(bool, i64) -> Vec<HostProcessInfo> + Send + Sync + 'static,
    ) -> Self {
        self.asking(move |lives, gone_for| Ok(rows(lives, gone_for)))
    }

    fn asking(
        mut self,
        rows: impl Fn(bool, i64) -> Result<Vec<HostProcessInfo>, HostError> + Send + Sync + 'static,
    ) -> Self {
        let listing = Arc::new(Scripted {
            alive: Arc::clone(&self.alive),
            clock: self.clock,
            gone_at: Mutex::default(),
            calls: Mutex::default(),
            rows: Box::new(rows),
        });
        self.stops.listing = Some(Arc::clone(&listing) as Arc<dyn ProcessListing>);
        self.listing = Some(listing);
        self
    }

    async fn stop(&self) -> Vec<PreviewStopResult> {
        self.stops.stop(&[WORKTREE.to_owned()]).await
    }

    /// How the one preview went.
    async fn stop_one(&self) -> Value {
        let results = self.stop().await;
        assert_eq!(results.len(), 1);
        serde_json::to_value(&results[0]).unwrap()
    }

    fn has(&self, ending: &str) -> bool {
        self.files.exists(&file(WORKTREE, 5174, ending))
    }

    fn temporary_files(&self) -> usize {
        let left = self.files.left();
        left.keys().filter(|path| path.ends_with(".tmp")).count()
    }

    fn calls(&self) -> usize {
        *self.listing.as_ref().unwrap().calls.lock().unwrap()
    }
}

fn row(pid: u32, ppid: u32, comm: &str) -> HostProcessInfo {
    HostProcessInfo {
        pid,
        ppid,
        comm: comm.to_owned(),
        started_by_shell: None,
    }
}

/// This process, and the launcher while it lives.
fn usual(launcher_lives: bool) -> Vec<HostProcessInfo> {
    let mut rows = vec![row(OWN, PARENT, "node")];
    if launcher_lives {
        rows.push(row(DEV, SHELL, "node"));
    }
    rows
}

#[tokio::test(start_paused = true)]
async fn asks_through_the_stop_file_and_waits_for_the_exit() {
    let rig = rig().launch(WORKTREE, 5174, DEV, Mode::Stops(300));
    let result = rig.stop_one().await;
    assert_eq!(
        result,
        json!({ "worktreePath": WORKTREE, "port": 5174, "pid": DEV, "outcome": "stopped", "elapsedMs": result["elapsedMs"], "tree": null })
    );
    let elapsed = result["elapsedMs"].as_i64().unwrap();
    assert!((300..=450).contains(&elapsed), "{elapsed}");
    let stop = &rig.files.left()[&file(WORKTREE, 5174, "stop")];
    assert_eq!(stop, "worktree-removal");
    assert_eq!(rig.temporary_files(), 0);
}

#[tokio::test(start_paused = true)]
async fn stops_nothing_that_is_no_running_preview() {
    let rig = rig();
    for (port, pid) in [
        (5174, "4242"),
        (5175, "1"),
        (5176, "2"),
        (5177, "text"),
        (5178, "0"),
        (5179, "-100"),
        (5180, "99999999999"),
    ] {
        let path = file(WORKTREE, port, "pid");
        rig.files.write(&path, pid.as_bytes()).unwrap();
    }
    let other = format!("{WORKTREE}/.kangentic/preview-x.pid");
    rig.files.write(&other, b"1").unwrap();
    let worktrees = [WORKTREE.to_owned(), "/bare".to_owned()];
    assert_eq!(rig.stops.stop(&worktrees).await, []);
    assert_eq!(rig.files.left().len(), 8);
}

/// One beside the file of a launcher that is gone, and one by itself.
#[tokio::test(start_paused = true)]
async fn leaves_the_stop_file_of_a_preview_that_is_gone_as_it_is() {
    let rig = rig();
    let old = [
        (file(WORKTREE, 5174, "pid"), "4242\n"),
        (file(WORKTREE, 5174, "stop"), "2026-01-01T00:00:00.000Z"),
        (file(WORKTREE, 5175, "stop"), "worktree-removal"),
    ];
    for (path, text) in &old {
        rig.files.write(path, text.as_bytes()).unwrap();
    }
    assert_eq!(rig.stop().await, []);
    assert_eq!(rig.clock.since_start(), 0);
    let left = rig.files.left();
    assert_eq!(left.len(), old.len());
    for (path, text) in &old {
        assert_eq!(left[path], *text);
    }
}

#[tokio::test(start_paused = true)]
async fn leaves_one_that_never_answers_to_the_reap() {
    let rig = rig()
        .launch(WORKTREE, 5174, DEV, Mode::Deaf)
        .within(300, 5000)
        .listing(|lives, _| usual(lives));
    let result = rig.stop_one().await;
    assert_eq!(
        (&result["outcome"], &result["elapsedMs"], &result["tree"]),
        (&json!("unacknowledged"), &json!(300), &Value::Null)
    );
    assert!(rig.has("stop"));
}

#[tokio::test(start_paused = true)]
async fn gives_up_on_one_that_answered_and_stayed() {
    let rig = rig()
        .launch(WORKTREE, 5174, DEV, Mode::Hangs)
        .within(300, 900);
    let result = rig.stop_one().await;
    assert_eq!(
        (&result["outcome"], &result["elapsedMs"]),
        (&json!("timed-out"), &json!(900))
    );
}

#[tokio::test(start_paused = true)]
async fn only_waits_for_one_that_is_stopping_already() {
    let rig = rig()
        .launch(WORKTREE, 5174, DEV, Mode::Exits(850))
        .within(300, 5000);
    let marker = file(WORKTREE, 5174, "stopping");
    rig.files.write(&marker, b"100").unwrap();
    let result = rig.stop_one().await;
    assert_eq!(
        (&result["outcome"], &result["elapsedMs"]),
        (&json!("stopped"), &json!(900))
    );
    assert!(!rig.has("stop"));
}

#[tokio::test(start_paused = true)]
async fn takes_an_old_marker_for_none() {
    let rig = rig()
        .launch(WORKTREE, 5174, DEV, Mode::Deaf)
        .within(300, 2000);
    let marker = file(WORKTREE, 5174, "stopping");
    rig.files.write(&marker, b"100").unwrap();
    // The files in memory are all from the start.
    sleep(Duration::from_secs(60)).await;
    let result = rig.stop_one().await;
    assert_eq!(result["outcome"], "unacknowledged");
    assert!(rig.has("stop"));
}

#[tokio::test(start_paused = true)]
async fn stops_all_at_once() {
    let rig = rig().launch(WORKTREE, 5174, DEV, Mode::Stops(1000)).launch(
        "/second",
        5180,
        101,
        Mode::Stops(1000),
    );
    let worktrees = [WORKTREE.to_owned(), "/second".to_owned()];
    let results = rig.stops.stop(&worktrees).await;
    let pids: Vec<u32> = results.iter().map(|result| result.pid).collect();
    assert_eq!(pids, [DEV, 101]);
    assert!(rig.clock.since_start() < 1300);
}

#[tokio::test(start_paused = true)]
async fn ends_at_once_when_the_stop_file_cannot_be_written() {
    let rig = rig().launch(WORKTREE, 5174, DEV, Mode::Deaf);
    rig.files.hold(&file(WORKTREE, 5174, "stop"));
    let result = rig.stop_one().await;
    assert_eq!(
        (&result["outcome"], &result["elapsedMs"]),
        (&json!("unacknowledged"), &json!(0))
    );
    assert_eq!(rig.temporary_files(), 0);
}

#[tokio::test(start_paused = true)]
async fn waits_for_the_shell_and_for_a_child_of_the_last_moment() {
    let preview = || rig().launch(WORKTREE, 5174, DEV, Mode::Stops(100));
    let shell = preview().listing(|lives, gone_for| {
        let mut rows = usual(lives);
        if gone_for < 400 {
            rows.push(row(SHELL, 9, "cmd"));
        }
        rows
    });
    let result = shell.stop_one().await;
    assert_eq!(
        result["tree"],
        json!({ "outcome": "gone", "elapsedMs": 400 })
    );
    // The time of the launcher alone.
    assert!(result["elapsedMs"].as_i64().unwrap() < 300);

    let late_child = preview().listing(|lives, gone_for| {
        let mut rows = usual(lives);
        if !lives && gone_for < 400 {
            rows.push(row(LATE_CHILD, DEV, "node"));
        }
        rows
    });
    let result = late_child.stop_one().await;
    assert_eq!(
        result["tree"],
        json!({ "outcome": "gone", "elapsedMs": 400 })
    );
}

#[tokio::test(start_paused = true)]
async fn names_what_is_left_at_the_bound() {
    let mut rig = rig()
        .launch(WORKTREE, 5174, DEV, Mode::Stops(100))
        .listing(|lives, _| [usual(lives), vec![row(SHELL, 9, "cmd")]].concat());
    rig.stops.bounds.tree_ms = 400;
    let result = rig.stop_one().await;
    assert_eq!(result["outcome"], "stopped");
    assert_eq!(
        result["tree"],
        json!({ "outcome": "listed", "elapsedMs": 400, "leftovers": ["cmd 200"] })
    );
}

/// What is listed once the launcher is gone, with the name its shell's pid has then.
async fn tree_when_the_shell_is_then(name: &'static str) -> Value {
    let mut rig = rig()
        .launch(WORKTREE, 5174, DEV, Mode::Stops(100))
        .listing(move |lives, _| {
            let mut rows = usual(lives);
            rows.push(row(SHELL, 9, if lives { "cmd" } else { name }));
            if !lives {
                rows.push(row(STRANGER, SHELL, "notepad"));
            }
            rows
        });
    rig.stops.bounds.tree_ms = 600;
    let result = rig.stop_one().await;
    assert!(rig.calls() > 1);
    result["tree"].clone()
}

#[tokio::test(start_paused = true)]
async fn follows_a_pid_only_under_its_name() {
    let same = tree_when_the_shell_is_then("cmd").await;
    assert_eq!(same["leftovers"], json!(["cmd 200", "notepad 202"]));
    let reused = tree_when_the_shell_is_then("chrome").await;
    assert_eq!(reused, json!({ "outcome": "gone", "elapsedMs": 0 }));
}

#[tokio::test(start_paused = true)]
async fn never_waits_for_another_parent_or_for_itself() {
    let gone = json!({ "outcome": "gone", "elapsedMs": 0 });
    let preview = || rig().launch(WORKTREE, 5174, DEV, Mode::Stops(100));
    // The parent is no shell of the launcher.
    let terminal = preview()
        .listing(|lives, _| [usual(lives), vec![row(SHELL, 9, "windowsterminal")]].concat());
    assert_eq!(terminal.stop_one().await["tree"], gone);
    // This process, listed below the launcher.
    let itself = preview().listing(|lives, _| {
        let mut rows = usual(lives);
        rows[0].ppid = DEV;
        rows
    });
    assert_eq!(itself.stop_one().await["tree"], gone);
    // Its parent, listed below the shell.
    let parent = preview().listing(|lives, _| {
        let mut rows = [usual(lives), vec![row(PARENT, SHELL, "node")]].concat();
        if lives {
            rows.push(row(SHELL, 9, "cmd"));
        }
        rows
    });
    assert_eq!(parent.stop_one().await["tree"], gone);
}

#[tokio::test(start_paused = true)]
async fn ends_with_the_launcher_when_there_is_no_list() {
    let rig = rig()
        .launch(WORKTREE, 5174, DEV, Mode::Stops(100))
        .listing(|_, _| Vec::new());
    let result = rig.stop_one().await;
    assert_eq!(
        (&result["outcome"], &result["tree"]),
        (&json!("stopped"), &Value::Null)
    );
    assert!(rig.calls() > 0);
}

#[tokio::test(start_paused = true)]
async fn waits_for_no_tree_it_cannot_see() {
    let preview = || rig().launch(WORKTREE, 5174, DEV, Mode::Stops(100));
    let failed = || HostError("the host is gone".to_owned());
    let without_launcher = |_, _| vec![row(OWN, PARENT, "node"), row(SHELL, 9, "cmd")];
    for (case, rig) in [
        // The list is empty, or fails, once the launcher is gone.
        (
            "empties",
            preview().listing(|lives, _| if lives { usual(true) } else { Vec::new() }),
        ),
        (
            "fails",
            preview().asking(move |lives, _| {
                if lives {
                    Ok(usual(true))
                } else {
                    Err(failed())
                }
            }),
        ),
        ("always fails", preview().asking(move |_, _| Err(failed()))),
        ("without the launcher", preview().listing(without_launcher)),
    ] {
        let result = rig.stop_one().await;
        let ended = (&result["outcome"], &result["tree"]);
        assert_eq!(ended, (&json!("stopped"), &Value::Null), "{case}");
    }
}

/// A process can be listed before the one that started it.
#[tokio::test(start_paused = true)]
async fn finds_the_child_of_a_child_wherever_it_is_listed() {
    let mut rig = rig()
        .launch(WORKTREE, 5174, DEV, Mode::Stops(100))
        .listing(|lives, _| {
            let below = [
                row(300, LATE_CHILD, "electron"),
                row(LATE_CHILD, DEV, "node"),
            ];
            [below.to_vec(), usual(lives)].concat()
        });
    rig.stops.bounds.tree_ms = 100;
    let result = rig.stop_one().await;
    assert_eq!(
        result["tree"]["leftovers"],
        json!(["electron 300", "node 201"])
    );
}

/// The line of `worktree-preview-stop.ts` for each preview, with every way one can go.
#[tokio::test(start_paused = true)]
async fn says_in_the_log_how_each_stop_went() {
    let log = Log::listen();
    let said = async |rig: Rig| {
        let result = rig.stop_one().await;
        let line = log.holding("[PREVIEW-STOP]").pop().unwrap();
        let start = "INFO message=[PREVIEW-STOP] Preview on port 5174 (pid 100) in worktree: ";
        let told = line.strip_prefix(start).unwrap_or(&line).to_owned();
        (told, result["elapsedMs"].as_i64().unwrap())
    };
    let preview = |mode| rig().launch(WORKTREE, 5174, DEV, mode);

    let (told, elapsed) = said(preview(Mode::Stops(100))).await;
    assert_eq!(told, format!("stopped after {elapsed} ms"));

    let (told, _) = said(preview(Mode::Deaf).within(300, 5000)).await;
    assert_eq!(told, "unacknowledged after 300 ms");

    let (told, _) = said(preview(Mode::Hangs).within(300, 900)).await;
    assert_eq!(told, "timed-out after 900 ms");

    let gone = preview(Mode::Stops(100)).listing(|lives, gone_for| {
        let mut rows = usual(lives);
        if gone_for < 400 {
            rows.push(row(SHELL, 9, "cmd"));
        }
        rows
    });
    let (told, elapsed) = said(gone).await;
    let tree = "the rest of its tree exited 400 ms later";
    assert_eq!(told, format!("stopped after {elapsed} ms; {tree}"));

    let mut left = preview(Mode::Stops(100))
        .listing(|lives, _| [usual(lives), vec![row(SHELL, 9, "cmd")]].concat());
    left.stops.bounds.tree_ms = 400;
    let (told, elapsed) = said(left).await;
    let tree = "still listed 400 ms later: cmd 200";
    assert_eq!(told, format!("stopped after {elapsed} ms; {tree}"));
}

/// Every process is there, and none can be started.
struct AllAlive;

impl Processes for AllAlive {
    fn spawn(&self, command: &str, _: &[String], _: &SpawnOptions) -> Child {
        unreachable!("{command}")
    }

    fn signal(&self, _: SignalTarget, signal: Option<Signal>) -> Result<(), SignalError> {
        assert!(signal.is_none(), "a preview is asked to stop, never ended");
        Ok(())
    }
}

/// The preview that runs in a worktree that is about to go is told to stop, by the file its launcher waits for.
#[tokio::test]
async fn a_preview_in_a_worktree_is_asked_to_stop_by_its_file() {
    let folder = tempfile::tempdir().unwrap();
    let kept = folder.path().join(".kangentic");
    fs::create_dir(&kept).unwrap();
    fs::write(kept.join("preview-5200.pid"), "4242").unwrap();
    let stops = PreviewStops {
        files: Arc::new(SystemFiles),
        processes: Arc::new(AllAlive),
        clock: Arc::new(Virtual::new()),
        platform: Platform::current(),
        own_pid: 1,
        parent_pid: None,
        listing: None,
        bounds: PreviewStopBounds {
            acknowledge_ms: 0,
            stop_ms: 0,
            tree_ms: 0,
        },
    };
    let worktrees = [folder.path().to_str().unwrap().to_owned()];
    stops.stop(&worktrees).await;
    let said = fs::read_to_string(kept.join("preview-5200.stop")).unwrap();
    assert_eq!(said, "worktree-removal");
}
