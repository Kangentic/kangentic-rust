//! The crash records. The values are the ones of `diagnostics-crash-capture.test.ts`,
//! `crash-capture-host-memory.test.ts`, `push-callback-guard.test.ts` and the crash capture part of
//! `error-reporting-worktree-session-crash-behavior.test.ts`.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use jiff::tz::TimeZone;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files as _;
use kangentic_agent_common::node_path::WorkingDirectory;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_diagnostics::crashes::crash_capture::MainFailure;
use kangentic_diagnostics::crashes::push_callback::PushCallbackReports;
use kangentic_diagnostics::gpu::gpu_health::{FeatureStatus, GpuHealth};
use kangentic_diagnostics::gpu::linux_gpu_zygote::LinuxGpuZygoteProbe;
use kangentic_diagnostics::install::{Diagnostics, DiagnosticsOptions};
use kangentic_diagnostics::lag::event_loop_lag::LagMonitor;
use kangentic_diagnostics::memory::host_memory::{HostMemory, HostMemoryOptions, LowMemorySpells};
use kangentic_shared_types::{CrashRecord, CrashRecordVersions, LogEntryLevel, Number};
use serde_json::{Value, json};
use tokio::runtime::Runtime;

use crate::health::{Events, Processes, fake_windows, no_atomic_write};
use crate::lag::{HandClock, START_MS};
use crate::memory::MemoryFiles;

const CRASHES: &str = "/repos/app/.kangentic/logs/crashes";
const GPU_FILE: &str = "/config/kangentic/gpu-health.json";

#[derive(Default)]
struct Reports {
    sent: Mutex<Vec<(Caught, ReportDetails)>>,
    is_quitting: AtomicBool,
}

impl ErrorReports for Reports {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        self.sent.lock().unwrap().push((error.clone(), details));
        true
    }

    fn is_shutting_down(&self) -> bool {
        self.is_quitting.load(Ordering::Relaxed)
    }
}

struct App {
    diagnostics: Diagnostics,
    files: Arc<MemoryFiles>,
    clock: Arc<HandClock>,
    reports: Arc<Reports>,
    host_memory: Arc<HostMemory>,
    root: Arc<Mutex<Option<String>>>,
    overlay: Arc<AtomicBool>,
    _runtime: Runtime,
}

fn app_on(files: MemoryFiles, platform: Platform) -> App {
    let runtime = Runtime::new().unwrap();
    let (files, clock, reports) = (
        Arc::new(files),
        HandClock::new(),
        Arc::new(Reports::default()),
    );
    let host_memory = Arc::new(HostMemory::new(fake_windows(0.5), clock.clone(), false));
    let root = Arc::new(Mutex::new(Some("/repos/app".to_owned())));
    let overlay = Arc::new(AtomicBool::new(false));
    let (asked_root, asked_overlay) = (Arc::clone(&root), Arc::clone(&overlay));
    let is_linux = platform == Platform::Linux;
    let diagnostics = Diagnostics::new(DiagnosticsOptions {
        files: files.clone(),
        runtime: runtime.handle().clone(),
        platform,
        clock: clock.clone(),
        monitor: Arc::new(LagMonitor::new(clock.clone())),
        project_root: Arc::new(move || asked_root.lock().unwrap().clone()),
        config_directory: "/config/kangentic".to_owned(),
        data_directory: None,
        activity_debug_overlay: Box::new(move || asked_overlay.load(Ordering::Relaxed)),
        persists_console_logs: Box::new(|| false),
        records_ipc_traffic: Box::new(|| true),
        time_zone: TimeZone::UTC,
        echo: Box::new(|_, _| {}),
        versions: versions(),
        gpu_health: Arc::new(GpuHealth::new(
            files.clone(),
            no_atomic_write(),
            clock.clone(),
            Arc::new(Events::default()),
            GPU_FILE,
            "1.2.3",
        )),
        zygote_probe: is_linux.then(|| LinuxGpuZygoteProbe::new(files.clone(), 10, "/proc")),
        host_memory: host_memory.clone(),
        reports: reports.clone(),
    });
    App {
        diagnostics,
        files,
        clock,
        reports,
        host_memory,
        root,
        overlay,
        _runtime: runtime,
    }
}

fn app() -> App {
    app_on(MemoryFiles::default(), Platform::Linux)
}

impl App {
    fn records(&self, directory: &str) -> Vec<(String, Value)> {
        let left = self.files.left().into_iter();
        let records = left.filter_map(|(path, text)| {
            let name = path.strip_prefix(directory)?.strip_prefix('/')?.to_owned();
            Some((name, serde_json::from_str(&text).unwrap()))
        });
        records.collect()
    }

    fn one_record(&self) -> Value {
        let mut records = self.records(CRASHES);
        assert_eq!(records.len(), 1);
        records.remove(0).1
    }

    /// The message, the tags and the fingerprint of each report.
    fn sent(&self) -> Vec<Value> {
        sent_to(&self.reports)
    }
}

fn sent_to(reports: &Reports) -> Vec<Value> {
    let sent = reports.sent.lock().unwrap();
    let report = |(error, details): &(Caught, ReportDetails)| json!({ "message": error.to_string(), "stack": error.error().stack, "tags": details.tags, "fingerprint": details.fingerprint });
    sent.iter().map(report).collect()
}

fn versions() -> CrashRecordVersions {
    CrashRecordVersions {
        kangentic: "1.2.3".to_owned(),
        electron: "1".to_owned(),
        node: "1".to_owned(),
        chrome: "1".to_owned(),
    }
}

fn status(compositing: &str) -> Option<FeatureStatus> {
    Some(FeatureStatus::from_iter([(
        "gpu_compositing".to_owned(),
        compositing.into(),
    )]))
}

fn record(change: &Value) -> CrashRecord {
    let mut record = json!({
        "ts": "2026-05-06T12:34:56.789Z",
        "kind": "renderer-window-error",
        "source": "preload",
        "message": "Cannot read properties of undefined (reading 'Fix Acme billing')",
        "stack": "TypeError: Cannot read properties of undefined (reading 'Fix Acme billing')\n    at onConfigChanged (index.js:1:2)",
        "origin": null,
        "context": { "pushCallback": "config.onChanged", "errorName": "TypeError" },
        "versions": versions(),
    });
    for (name, value) in change.as_object().unwrap() {
        record[name] = value.clone();
    }
    serde_json::from_value(record).unwrap()
}

#[test]
fn writes_what_a_page_reports_as_it_came() {
    let app = app();
    let reported = record(&json!({ "source": "renderer", "context": { "line": 12, "col": 3 } }));
    app.diagnostics.crashes.page_reported(&reported, true);
    let left = app.files.left();
    let text = &left[&format!("{CRASHES}/2026-05-06T12-34-56-789Z.json")];
    assert_eq!(*text, serde_json::to_string_pretty(&reported).unwrap());
    assert!(app.sent().is_empty());
}

#[test]
fn a_crash_with_no_project_open_goes_to_the_apps_own_folder() {
    let app = app();
    *app.root.lock().unwrap() = None;
    app.diagnostics
        .crashes
        .main_process_failed(MainFailure::UnhandledRejection, "gone", None);
    let records = app.records("/config/kangentic/logs/crashes");
    let expected = json!({
        "ts": "2026-11-24T04:00:00.000Z", "kind": "main-unhandled-rejection", "source": "main", "message": "gone",
        "stack": "Error: gone", "origin": null, "context": null, "versions": versions(),
    });
    assert_eq!(
        records,
        [("2026-11-24T04-00-00-000Z.json".to_owned(), expected)]
    );
}

#[test]
fn a_folder_that_cannot_be_made_costs_the_record_and_nothing_else() {
    let refuse = |_: &str, _: &str| Err(io::ErrorKind::PermissionDenied.into());
    let app = app_on(MemoryFiles::with_hook(refuse), Platform::Windows);
    app.diagnostics
        .crashes
        .main_process_failed(MainFailure::UncaughtException, "gone", None);
    assert!(app.files.left().is_empty());
}

#[test]
fn a_page_that_dies_carries_the_last_reading_of_memory() {
    let app = app();
    let die = |url: &str| {
        let (crashes, code) = (&app.diagnostics.crashes, Number::new(1.0));
        crashes.render_process_gone("oom", code, Some(url.to_owned()));
        app.one_record()
    };
    let first = die("http://localhost:5173/");
    assert_eq!(first["kind"], "render-process-gone");
    assert_eq!(first["source"], "renderer");
    assert_eq!(first["message"], "Render process gone: oom");
    assert_eq!(first["origin"], "http://localhost:5173/");
    assert_eq!(
        first["context"],
        json!({ "reason": "oom", "exitCode": 1, "hostMemory": null })
    );
    let options = HostMemoryOptions {
        processes: Arc::new(Processes(Vec::new())),
        live_session_count: Box::new(|| None),
        on_spell_start: Box::new(|_| {}),
        on_sample: Box::new(|_| {}),
    };
    app.host_memory
        .tick(&mut LowMemorySpells::default(), &options);
    let second = die("");
    assert_eq!(second["origin"], Value::Null);
    assert_eq!(
        second["context"]["hostMemory"],
        json!(app.host_memory.last_sample())
    );
    assert_eq!(second["context"]["hostMemory"]["platform"], "win32");
}

#[test]
fn a_preload_error_is_reported_for_the_apps_own_windows() {
    let app = app();
    let error = Caught::named("TypeError", "boom");
    app.diagnostics
        .crashes
        .preload_failed("preload.js", &error, false);
    assert!(app.sent().is_empty());
    let record = app.one_record();
    assert_eq!(record["kind"], "preload-error");
    assert_eq!(record["source"], "preload");
    assert_eq!(record["message"], "boom");
    assert_eq!(record["origin"], "preload.js");
    assert_eq!(record["stack"], json!(error.error().stack));
    app.diagnostics
        .crashes
        .preload_failed("preload.js", &error, true);
    let sent = &app.sent()[0];
    assert_eq!(sent["message"], "Handled preload failure: TypeError");
    let tags = json!({ "kind": "preload_error", "source": "preload", "error_name": "TypeError" });
    assert_eq!(sent["tags"], tags);
}

#[test]
fn a_gpu_process_that_dies_is_kept_twice() {
    let app = app();
    let die = |reason: &str, code: Option<i32>| {
        let crashes = &app.diagnostics.crashes;
        crashes.gpu_process_gone(reason, code.map(Number::from), status("enabled"));
    };
    die("clean-exit", Some(0));
    assert!(app.files.left().is_empty());
    die("crashed", Some(5));
    app.clock.set_now(START_MS + 1000);
    die("killed", Some(1));
    app.clock.set_now(START_MS + 2000);
    die("launch-failed", None);
    app.clock.set_now(START_MS + 3000);
    app.reports.is_quitting.store(true, Ordering::Relaxed);
    die("launch-failed", Some(1002));
    let records = app.records(CRASHES);
    let told: Vec<_> = records
        .iter()
        .map(|(_, record)| (record["message"].as_str().unwrap(), &record["context"]))
        .collect();
    let context = |reason: &str, code: Value, is_fault: bool, quit: bool| json!({ "reason": reason, "exitCode": code, "gpuFault": is_fault, "quitBegun": quit });
    let expected = [
        (
            "GPU process gone: crashed",
            &context("crashed", json!(5), true, false),
        ),
        (
            "GPU process gone: killed (not a GPU fault)",
            &context("killed", json!(1), false, false),
        ),
        (
            "GPU process gone: launch-failed",
            &context("launch-failed", Value::Null, true, false),
        ),
        (
            "GPU process gone: launch-failed (not a GPU fault)",
            &context("launch-failed", json!(1002), false, true),
        ),
    ];
    assert_eq!(told, expected);
    assert!(
        records
            .iter()
            .all(|(_, record)| record["kind"] == "gpu-process-gone" && record["source"] == "gpu")
    );
    let health: Value = serde_json::from_str(&app.files.left()[GPU_FILE]).unwrap();
    assert_eq!(health["count"], 4);
    assert_eq!(health["deaths"][0]["compositing"], "enabled");
    assert_eq!(health["deaths"][3]["quitBegun"], true);
}

#[test]
fn a_change_of_the_gpu_is_kept_with_the_zygote_on_linux() {
    let files = MemoryFiles::default();
    for (path, text) in [
        ("/proc/10/task/10/children", "20 "),
        (
            "/proc/20/cmdline",
            "app\0--type=zygote\0--no-zygote-sandbox\0",
        ),
        ("/proc/20/stat", "20 (app) S 10 1"),
    ] {
        files.write(path, text.as_bytes()).unwrap();
    }
    let app = app_on(files, Platform::Linux);
    app.diagnostics
        .crashes
        .gpu_info_updated(status("disabled_software"));
    assert!(!app.files.left().contains_key(GPU_FILE));
    app.files.remove_file("/proc/20/stat").unwrap();
    app.diagnostics
        .crashes
        .gpu_info_updated(status("disabled_software"));
    let health: Value = serde_json::from_str(&app.files.left()[GPU_FILE]).unwrap();
    assert_eq!(health["modeChanges"][0]["linux"]["zygote"], "dead");
    assert!(app.records(CRASHES).is_empty());
}

#[test]
fn a_listener_of_a_page_is_reported_by_its_method_without_its_message() {
    let app = app();
    app.diagnostics
        .crashes
        .page_reported(&record(&json!({})), false);
    assert!(app.sent().is_empty());
    app.diagnostics
        .crashes
        .page_reported(&record(&json!({})), true);
    let sent = app.sent().remove(0);
    assert_eq!(
        sent["message"],
        "Handled preload_callback failure: TypeError"
    );
    let tags = json!({ "method": "config.onChanged", "source": "preload_callback", "error_name": "TypeError" });
    assert_eq!(sent["tags"], tags);
    assert_eq!(
        sent["fingerprint"],
        json!(["preload-callback", "config.onChanged"])
    );
    assert!(
        sent["stack"]
            .as_str()
            .unwrap()
            .contains("at onConfigChanged")
    );
    assert!(!sent.to_string().to_lowercase().contains("acme"));
}

#[test]
fn a_listeners_report_sends_no_free_text() {
    let reports = Arc::new(Reports::default());
    let callbacks = PushCallbackReports::new(reports.clone());
    let hostile = "Fix Acme billing /Users/dev";
    assert!(callbacks.report(&record(&json!({
        "context": { "pushCallback": "config.onChanged", "errorName": hostile },
        "stack": format!("{hostile}: boom\n    at onConfigChanged (index.js:1:2)"),
    }))));
    let sent = sent_to(&reports).remove(0);
    assert_eq!(sent["message"], "Handled preload_callback failure: Error");
    assert_eq!(sent["tags"]["error_name"], "Error");
    assert!(
        sent["stack"]
            .as_str()
            .unwrap()
            .contains("at onConfigChanged")
    );
    assert!(!sent.to_string().contains("Acme") && !sent.to_string().contains("/Users/dev"));

    assert!(!callbacks.report(&record(&json!({ "source": "renderer" }))));
    assert!(!callbacks.report(&record(&json!({ "context": null }))));
    assert!(!callbacks.report(&record(&json!({ "context": { "pushCallback": "" } }))));
    let path =
        json!({ "context": { "pushCallback": "C:/Users/dev/a.js", "errorName": "TypeError" } });
    callbacks.report(&record(&path));
    assert_eq!(sent_to(&reports)[1]["tags"]["method"], "unknown");
}

/// The name `PictureThreads` of kangentic-artifacts gives its threads.
const PICTURE_THREAD: &str = "artifact-picture";

/// The hook is the whole process's, so the panics of the tests on other threads go to the hook before it.
#[test]
fn a_panic_leaves_a_record_and_a_closed_terminal_does_not() {
    let app = app();
    let previous = Arc::new(std::panic::take_hook());
    std::panic::set_hook(Box::new(|_| {}));
    app.diagnostics.crashes.install_panic_hook();
    let (installed, others) = (std::panic::take_hook(), Arc::clone(&previous));
    let this_thread = std::thread::current().id();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        if thread.id() == this_thread || thread.name() == Some(PICTURE_THREAD) {
            installed(info);
        } else {
            others(info);
        }
    }));
    // What `println!` panics with, and the codes of this system for a reader that is gone and a full disk.
    let print_fails = |code: i32| {
        let error = io::Error::from_raw_os_error(code).to_string();
        std::panic::catch_unwind(|| panic!("failed printing to stdout: {error}"))
    };
    let (closed_code, full_code) = if cfg!(windows) { (232, 112) } else { (32, 28) };
    let closed = print_fails(closed_code);
    let picture = std::thread::Builder::new().name(PICTURE_THREAD.to_owned());
    let picture = picture
        .spawn(|| panic!("a damaged picture"))
        .unwrap()
        .join();
    let left_by_harmless = app.records(CRASHES);
    let full = print_fails(full_code);
    let left_by_full = app.records(CRASHES);
    app.clock.set_now(START_MS + 1000);
    let boom = std::panic::catch_unwind(|| panic!("boom of the crash test"));
    std::panic::set_hook(Box::new(move |info| previous(info)));
    assert!(closed.is_err() && picture.is_err() && full.is_err() && boom.is_err());
    assert!(left_by_harmless.is_empty());
    let [(_, full)] = &left_by_full[..] else {
        panic!("one record")
    };
    let message = full["message"].as_str().unwrap();
    assert!(message.starts_with("failed printing to stdout: "));
    let record = app.records(CRASHES).remove(1).1;
    assert_eq!(record["kind"], "main-uncaught-exception");
    assert_eq!(record["message"], "boom of the crash test");
    let stack = record["stack"].as_str().unwrap();
    assert!(stack.starts_with("Error: boom of the crash test\n    at "));
    assert!(stack.contains("crashes.rs:"));
}

struct Home;

impl WorkingDirectory for Home {
    fn working_directory(&self, _: Option<&str>) -> String {
        "/home/dev".to_owned()
    }
}

#[test]
fn the_parts_share_the_project_and_the_queue() {
    let app = app();
    let diagnostics = &app.diagnostics;
    diagnostics
        .mirror
        .write(LogEntryLevel::Warn, vec!["careful".to_owned()]);
    let call = diagnostics.recorder.begin();
    assert!(call.is_some());
    diagnostics.queue.wait_until_written();
    let left = app.files.left();
    assert!(left["/repos/app/.kangentic/logs/2026-11-24.log"].contains("careful"));
    assert_eq!(diagnostics.debug_dump_directory(&Home), None);
    app.overlay.store(true, Ordering::Relaxed);
    let directory = diagnostics.debug_dump_directory(&Home);
    assert_eq!(directory.as_deref(), Some("/repos/app/.kangentic/debug"));
}
