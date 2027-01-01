//! The log of the console and the log of the messages between the app and its windows.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use jiff::Timestamp;
use jiff::tz::TimeZone;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files as _;
use kangentic_diagnostics::clock::MeasuringClock;
use kangentic_diagnostics::lag::event_loop_lag::LagMonitor;
use kangentic_diagnostics::logs::append_queue::AppendQueue;
use kangentic_diagnostics::logs::ipc_recorder::{
    IpcRecorder, IpcRecorderOptions, SAFE_CHANNELS, SAFE_PUSH_CHANNELS,
};
use kangentic_diagnostics::logs::log_mirror::{
    LogMirror, LogMirrorOptions, format_log_timestamp, print_to_terminal,
};
use kangentic_diagnostics::logs::project_log::{ProjectLogTarget, run_with_project_log};
use kangentic_shared_types::{IpcLogEntryError, LogEntryLevel, OrUnknown};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::runtime::Runtime;
use tracing_subscriber::layer::SubscriberExt as _;

use crate::load;
use crate::memory::MemoryFiles;

/// 2026-11-24T23:30:05.007Z
const NOW_MS: i64 = 1_795_563_005_007;

struct FixedClock;

/// Each look is 1.25 ms after the last, which is how long the recorded calls took.
#[derive(Default)]
struct TickingClock(Mutex<f64>);

impl MeasuringClock for TickingClock {
    fn now_ms(&self) -> i64 {
        NOW_MS
    }

    fn elapsed_ms(&self) -> f64 {
        let mut elapsed = self.0.lock().unwrap();
        *elapsed += 1.25;
        *elapsed
    }
}

impl MeasuringClock for FixedClock {
    fn now_ms(&self) -> i64 {
        NOW_MS
    }

    fn elapsed_ms(&self) -> f64 {
        0.0
    }
}

/// A queue over files in memory, and the runtime that writes for it.
struct Disk {
    files: Arc<MemoryFiles>,
    queue: AppendQueue,
    _runtime: Runtime,
}

impl Disk {
    fn new(files: &BTreeMap<String, String>) -> Self {
        let runtime = Runtime::new().unwrap();
        let files = Arc::new(MemoryFiles::new(files));
        Self {
            queue: AppendQueue::new(files.clone(), runtime.handle().clone()),
            files,
            _runtime: runtime,
        }
    }
}

type Printed = Arc<Mutex<Vec<String>>>;

fn mirror(disk: &Disk, project_root: Option<String>, persists: bool) -> (LogMirror, Printed) {
    let printed = Printed::default();
    let options = LogMirrorOptions {
        project_root: Box::new(move || project_root.clone()),
        persists_info_and_debug: Box::new(move || persists),
        config_directory: "/config/kangentic".to_owned(),
        time_zone: TimeZone::UTC,
        echo: Box::new({
            let printed = Arc::clone(&printed);
            move |level, line| printed.lock().unwrap().push(format!("{level}: {line}"))
        }),
    };
    let monitor = Arc::new(LagMonitor::new(Arc::new(FixedClock)));
    let mirror = LogMirror::new(
        disk.queue.clone(),
        Platform::Linux,
        Arc::new(FixedClock),
        monitor,
        options,
    );
    (mirror, printed)
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Line {
    Main {
        level: OrUnknown<LogEntryLevel>,
        args: Vec<String>,
        project: Option<Project>,
    },
    Renderer {
        renderer: String,
        message: String,
    },
}

#[derive(Deserialize)]
struct Project {
    name: String,
    path: Option<String>,
}

#[test]
fn prints_and_keeps_the_lines_the_original_does() {
    for case in load("log-mirror") {
        let disk = Disk::new(case.files());
        let (mirror, printed) = mirror(&disk, case.argument(0), case.argument(1));
        for line in case.argument::<Vec<Line>>(2) {
            match line {
                Line::Main {
                    level,
                    args,
                    project,
                } => {
                    let level = level.known().unwrap();
                    let write = || mirror.write(level, args);
                    match project {
                        Some(Project { name, path }) => {
                            run_with_project_log(
                                ProjectLogTarget::new(&name, path.as_deref()),
                                write,
                            );
                        }
                        None => write(),
                    }
                }
                Line::Renderer { renderer, message } => mirror.write_renderer(&renderer, &message),
            }
        }
        disk.queue.wait_until_written();
        case.assert_returns(&*printed.lock().unwrap());
        case.assert_files(&disk.files.left());
    }
}

#[test]
fn the_time_in_front_of_a_line_is_the_time_on_the_wall() {
    let zone = TimeZone::get("America/New_York").unwrap();
    for case in load("log-timestamp-new-york") {
        let time = Timestamp::from_millisecond(case.argument(0)).unwrap();
        case.assert_returns(&format_log_timestamp(time, &zone));
    }
}

#[test]
fn an_event_of_the_app_becomes_a_line() {
    let disk = Disk::new(&BTreeMap::new());
    let (mirror, printed) = mirror(&disk, None, true);
    let error = std::io::Error::other("disk gone");
    let error: &(dyn std::error::Error + 'static) = &error;
    kangentic_port_fixtures::keep_every_line();
    tracing::subscriber::with_default(tracing_subscriber::registry().with(mirror), || {
        tracing::error!(target: "kangentic_app", error, attempts = 2, name = "x y", "[X] failed: {}", 1);
        tracing::info!(target: "kangentic_app::board", "moved");
        tracing::debug!(target: "kangentic_app", ok = ?Some(true));
        tracing::trace!(target: "kangentic_app", "too fine");
        tracing::info!(target: "hyper::client", "a library talks");
        tracing::warn!(target: "hyper::client", "a library warns");
    });
    disk.queue.wait_until_written();
    let left = disk.files.left();
    let lines: Vec<Value> = left["/config/kangentic/logs/2026-11-24.log"]
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let line = |level: &str, args: &[&str]| json!({ "ts": "2026-11-24T23:30:05.007Z", "level": level, "source": "main", "args": args });
    let error = r#"{"name":"Error","message":"disk gone","stack":null}"#;
    let expected = [
        line("error", &["[X] failed: 1", error, "attempts=2", "name=x y"]),
        line("log", &["moved"]),
        line("debug", &["ok=Some(true)"]),
        line("warn", &["a library warns"]),
    ];
    assert_eq!(lines, expected);
    assert_eq!(printed.lock().unwrap()[1], "log: [23:30:05.007] moved");
}

/// Set in the copy of this program whose error output nobody reads.
const UNREAD: &str = "KANGENTIC_TEST_UNREAD_OUTPUT";

// runs-here: it starts a copy of this test program, which ends by itself.
#[test]
fn a_line_is_kept_when_the_terminal_is_gone() {
    if std::env::var_os(UNREAD).is_some() {
        // Goes on once the other end of the error output is closed.
        std::io::stdin().read_to_end(&mut Vec::new()).unwrap();
        let disk = Disk::new(&BTreeMap::new());
        let options = LogMirrorOptions {
            project_root: Box::new(|| None),
            persists_info_and_debug: Box::new(|| false),
            config_directory: "/config/kangentic".to_owned(),
            time_zone: TimeZone::UTC,
            echo: Box::new(print_to_terminal),
        };
        let monitor = Arc::new(LagMonitor::new(Arc::new(FixedClock)));
        let queue = disk.queue.clone();
        let mirror = LogMirror::new(
            queue,
            Platform::Linux,
            Arc::new(FixedClock),
            monitor,
            options,
        );
        mirror.write(LogEntryLevel::Error, vec!["disk gone".to_owned()]);
        disk.queue.wait_until_written();
        let left = disk.files.left();
        assert!(left["/config/kangentic/logs/2026-11-24.log"].contains("disk gone"));
        return;
    }
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "logs::a_line_is_kept_when_the_terminal_is_gone"])
        // Else the test program takes what is printed, and nothing is written to the closed end.
        .arg("--nocapture")
        .env(UNREAD, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stderr.take());
    drop(child.stdin.take());
    let ran = child.wait_with_output().unwrap();
    let said = String::from_utf8_lossy(&ran.stdout);
    assert!(ran.status.success() && said.contains("1 passed"), "{said}");
}

fn recorder(disk: &Disk, is_enabled: bool, max_log_file_bytes: Option<u64>) -> IpcRecorder {
    recorder_in(Some("/repos/app"), disk, is_enabled, max_log_file_bytes)
}

fn recorder_in(
    project_root: Option<&'static str>,
    disk: &Disk,
    is_enabled: bool,
    max_log_file_bytes: Option<u64>,
) -> IpcRecorder {
    let monitor = Arc::new(LagMonitor::new(Arc::new(FixedClock)));
    let options = IpcRecorderOptions {
        project_root: Box::new(move || project_root.map(str::to_owned)),
        is_enabled: Box::new(move || is_enabled),
        max_log_file_bytes,
    };
    let clock = Arc::new(TickingClock::default());
    IpcRecorder::new(disk.queue.clone(), Platform::Linux, clock, monitor, options)
}

#[derive(Deserialize)]
struct Entry {
    channel: String,
    direction: Option<String>,
    args: Value,
    #[serde(default, deserialize_with = "present")]
    result: Option<Value>,
    error: Option<IpcLogEntryError>,
}

fn present<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

fn record(recorder: &IpcRecorder, entry: Entry) {
    let args = entry.args.as_array().cloned().unwrap_or_default();
    if entry.direction.is_some() {
        recorder.record_push(&entry.channel, || args, false);
    } else {
        let call = recorder.begin().unwrap();
        recorder.finish(call, &entry.channel, || (args, entry.result), entry.error);
    }
}

#[test]
fn writes_the_lines_of_the_original_and_deletes_old_logs() {
    for case in load("ipc-log") {
        let disk = Disk::new(case.files());
        let recorder = recorder(&disk, true, None);
        for entry in case.argument::<Vec<Entry>>(0) {
            record(&recorder, entry);
        }
        disk.queue.wait_until_written();
        // The old logs are deleted on a thread of their own.
        let old = "/repos/app/.kangentic/logs/ipc-2026-11-16.jsonl.1";
        for _ in 0..1_000 {
            if !disk.files.exists(old) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        case.assert_files(&disk.files.left());
    }
}

/// What the log holds after one call with this answer.
fn recorded_result(result: Value) -> Value {
    let disk = Disk::new(&BTreeMap::new());
    let recorder = recorder(&disk, true, None);
    let call = recorder.begin().unwrap();
    recorder.finish(call, "task:list", || (Vec::new(), Some(result)), None);
    disk.queue.wait_until_written();
    let left = disk.files.left();
    let line = &left["/repos/app/.kangentic/logs/ipc-2026-11-24.jsonl"];
    serde_json::from_str::<Value>(line).unwrap()["result"].take()
}

#[test]
fn a_payload_that_is_far_too_long_is_counted_and_not_written_out() {
    for case in load("ipc-payload-marker") {
        let payload: Value = case.argument(0);
        let recorded = recorded_result(payload.clone());
        // The marker of a payload that was written out to be measured has no `atLeast`.
        let is_counted = recorded["atLeast"] == true;
        case.assert_returns(&is_counted.then_some(&recorded));
        if !is_counted && recorded["truncated"] != true {
            assert_eq!(recorded, payload);
        }
    }
}

#[test]
fn the_channels_written_in_full_are_the_same() {
    load("ipc-safe-channels")[0].assert_returns(&(SAFE_CHANNELS, SAFE_PUSH_CHANNELS));
}

#[test]
fn a_channel_that_is_not_listed_is_never_asked_for_its_payload() {
    let disk = Disk::new(&BTreeMap::new());
    let on = recorder(&disk, true, None);
    let call = on.begin().unwrap();
    on.finish(call, "config:set", || panic!("a secret was read"), None);
    on.record_push("session:data", || panic!("a secret was read"), true);
    disk.queue.wait_until_written();
    let left = disk.files.left();
    let lines: Vec<&str> = left["/repos/app/.kangentic/logs/ipc-2026-11-24.jsonl"]
        .lines()
        .collect();
    let ts = "2026-11-24T23:30:05.007Z";
    let hidden = |channel: &str| format!(r#"{{"redacted":true,"channel":"{channel}"}}"#);
    let (config, data) = (hidden("config:set"), hidden("session:data"));
    assert_eq!(
        lines,
        [
            format!(
                r#"{{"ts":"{ts}","channel":"config:set","args":{config},"result":{config},"durationMs":1.25}}"#
            ),
            format!(
                r#"{{"ts":"{ts}","channel":"session:data","direction":"out","args":{data},"durationMs":0,"error":{{"name":"PushDropped","message":"mainWindow destroyed; push not delivered"}}}}"#
            ),
        ]
    );
}

#[test]
fn nothing_is_recorded_with_the_setting_off_or_no_project_open() {
    let disk = Disk::new(&BTreeMap::new());
    let off = recorder(&disk, false, None);
    assert!(off.begin().is_none());
    off.record_push("task:createdByAgent", Vec::new, false);
    // With no project open there is no log to write to.
    for project_root in [None, Some("")] {
        let on = recorder_in(project_root, &disk, true, None);
        on.record_push("task:createdByAgent", Vec::new, false);
    }
    disk.queue.wait_until_written();
    assert!(disk.files.left().is_empty());
}

#[test]
fn a_full_log_is_turned_over_between_two_lines() {
    let disk = Disk::new(&BTreeMap::new());
    let recorder = recorder(&disk, true, Some(256));
    for _ in 0..12 {
        recorder.record_push("task:list", Vec::new, false);
        disk.queue.wait_until_written();
    }
    let left = disk.files.left();
    let primary = &left["/repos/app/.kangentic/logs/ipc-2026-11-24.jsonl"];
    let rotated = &left["/repos/app/.kangentic/logs/ipc-2026-11-24.jsonl.1"];
    for text in [primary, rotated] {
        assert!(text.len() <= 256 && !text.is_empty());
        assert!(
            text.lines()
                .all(|line| serde_json::from_str::<Value>(line).is_ok())
        );
    }
}
