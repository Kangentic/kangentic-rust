//! What reaches the SDK that sends reports, and what is changed in a report first. The last is compared with
//! a recording. The recorder refuses the SDK, so the calls to it are checked with the cases of the original's
//! own tests, against a fake.

use crate::common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use common::{
    MemoryFiles, PausedClock, SQLITE_BUSY_REPORT_DELAY_MS, cases, path_patterns, run_uptime, tags,
    wait,
};
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_analytics::analytics::crash_notice::CrashNoticeHolder;
use kangentic_analytics::analytics::error_reporting::{
    Attachment, AttachmentData, Capture, CaptureLevel, Captured, ErrorReporting, ErrorSink,
    ErrorSinkOff, ReportSurroundings, ReportedApp, SDK_OPTIONS, SdkOptions, is_ignored_error,
};
use kangentic_analytics::analytics::error_reporting::{DialResult, RelayDialOutcome};
use kangentic_analytics::analytics::event::ErrorEvent;
use kangentic_analytics::analytics::focus_clock::FocusClock;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails, ReportLevel};
use kangentic_analytics::analytics::minidump::read_minidump_identity;
use kangentic_analytics::analytics::native_crash::{
    NativeCrashContext, NativeCrashOwner, correct_native_crash_event, is_guest_page_crash_event,
    restore_own_renderer_process_tag,
};
use kangentic_analytics::analytics::run_state::{
    MachineReadings, RunState, RunStateSource, Tags, Unreadable, WindowReading,
};
use kangentic_analytics::analytics::run_uptime::{PreviousRun, QuitBy, RunExit};
use kangentic_analytics::outside::{BoxError, Clock, Platform};
use kangentic_error_reporting::breadcrumbs::Breadcrumb;
use kangentic_error_reporting::handled_error_copy::HandledErrorContexts;
use kangentic_shared_types::{HostMemorySample, Number};
use serde_json::{Map, Value, json};

const DEADLINE: i64 = 6000;

/// Stands in for the SDK.
struct FakeSink {
    has_destination: bool,
    fails: AtomicBool,
    started: Mutex<Vec<SdkOptions>>,
    captures: Mutex<Vec<Capture>>,
    /// Contexts, breadcrumbs and the user, as the SDK was given them.
    others: Mutex<Vec<Value>>,
}

impl FakeSink {
    fn answer(&self) -> Result<(), BoxError> {
        if self.fails.load(Ordering::SeqCst) {
            return Err("the SDK failed".into());
        }
        Ok(())
    }

    fn captures(&self) -> Vec<Capture> {
        self.captures.lock().unwrap().clone()
    }

    fn others(&self) -> Vec<Value> {
        self.others.lock().unwrap().clone()
    }

    fn keep(&self, other: Value) {
        self.others.lock().unwrap().push(other);
    }
}

impl ErrorSink for FakeSink {
    fn has_destination(&self) -> bool {
        self.has_destination
    }

    fn start(&self, options: &SdkOptions) -> Result<(), BoxError> {
        self.started.lock().unwrap().push(*options);
        self.answer()
    }

    fn set_user(&self, client_id: &str) {
        self.keep(json!(["user", client_id]));
    }

    fn set_context(&self, name: &str, context: Map<String, Value>) {
        self.keep(json!([name, context]));
    }

    fn add_breadcrumb(&self, crumb: Breadcrumb) {
        self.keep(json!([crumb.category, crumb.level, crumb.data]));
    }

    fn capture(&self, capture: Capture) -> Result<(), BoxError> {
        self.answer()?;
        self.captures.lock().unwrap().push(capture);
        Ok(())
    }
}

#[derive(Default)]
struct FakeSurroundings {
    quits: AtomicBool,
    kinds: Option<Tags>,
    project_roots: Vec<String>,
}

impl ReportSurroundings for FakeSurroundings {
    fn is_shutting_down(&self) -> bool {
        self.quits.load(Ordering::SeqCst)
    }

    fn descriptor_table(&self) -> Tags {
        tags([("at_report", "2048-4095")])
    }

    fn descriptor_kinds(&self) -> Option<Tags> {
        self.kinds.clone()
    }

    fn project_roots(&self) -> Vec<String> {
        self.project_roots.clone()
    }
}

/// A computer nothing is known of yet.
struct NoReadings;

impl MachineReadings for NoReadings {
    fn since_wake_bucket(&self, _now: i64) -> String {
        "none".to_owned()
    }

    fn cpu_speed_limit_bucket(&self) -> String {
        "unknown".to_owned()
    }
}

/// A window that is shown and focused until it is not.
struct FakeWindow(AtomicBool);

impl RunStateSource for FakeWindow {
    fn main_window(&self) -> Result<Option<WindowReading>, Unreadable> {
        Ok(Some(WindowReading {
            is_destroyed: false,
            is_minimized: !self.0.load(Ordering::SeqCst),
            is_visible: true,
        }))
    }

    fn app_focused(&self) -> Result<bool, Unreadable> {
        Ok(self.0.load(Ordering::SeqCst))
    }
}

/// How one test's app differs from an installed one on Windows.
struct App {
    platform: Platform,
    executable_path: String,
    is_packaged: bool,
    on_by_default: bool,
    home_directory: &'static str,
    surroundings: FakeSurroundings,
    has_destination: bool,
}

impl Default for App {
    fn default() -> Self {
        Self {
            platform: Platform::Windows,
            executable_path: "C:\\Programs\\Kangentic\\Kangentic.exe".to_owned(),
            is_packaged: true,
            on_by_default: true,
            home_directory: "C:\\Users\\dev",
            surroundings: FakeSurroundings::default(),
            has_destination: true,
        }
    }
}

struct World {
    reporting: ErrorReporting,
    sink: Arc<FakeSink>,
    surroundings: Arc<FakeSurroundings>,
    run_state: Arc<RunState>,
    crash_notices: Arc<CrashNoticeHolder>,
}

impl App {
    fn build(self) -> World {
        let clock: Arc<dyn Clock> = PausedClock::start();
        let runs = run_uptime(
            &Arc::new(MemoryFiles::default()),
            Arc::new(Mutex::new(QuitBy::User)),
        );
        let focus = Arc::new(FocusClock::default());
        let run_state = Arc::new(RunState::new(focus, runs, Box::new(NoReadings)));
        let crash_notices = Arc::new(CrashNoticeHolder::new(Arc::clone(&clock)));
        let sink = Arc::new(FakeSink {
            has_destination: self.has_destination,
            fails: AtomicBool::new(false),
            started: Mutex::default(),
            captures: Mutex::default(),
            others: Mutex::default(),
        });
        let surroundings = Arc::new(self.surroundings);
        let app = ReportedApp {
            platform: self.platform,
            executable_path: self.executable_path,
            version: "0.39.0".to_owned(),
            is_packaged: self.is_packaged,
            on_by_default: self.on_by_default,
            home_directory: self.home_directory.to_owned(),
            hard_shutdown_deadline_ms: DEADLINE,
            sqlite_busy_report_delay: Duration::from_millis(
                SQLITE_BUSY_REPORT_DELAY_MS.unsigned_abs(),
            ),
            folder_patterns: Box::new(path_patterns),
        };
        let reporting = ErrorReporting::new(
            app,
            Arc::clone(&sink) as Arc<dyn ErrorSink>,
            Arc::clone(&surroundings) as Arc<dyn ReportSurroundings>,
            Arc::clone(&run_state),
            Arc::clone(&crash_notices),
            clock,
            tokio::runtime::Handle::current(),
        );
        World {
            reporting,
            sink,
            surroundings,
            run_state,
            crash_notices,
        }
    }

    fn started(self) -> World {
        let world = self.build();
        world.reporting.init(None, None, None);
        world
    }
}

fn started() -> World {
    App::default().started()
}

fn failure() -> Caught {
    Caught::named("Error", "spawn failed")
}

fn with_tags<const COUNT: usize>(own: [(&str, &str); COUNT]) -> ReportDetails {
    ReportDetails {
        tags: tags(own),
        ..ReportDetails::default()
    }
}

fn contexts(name: &str, context: Value) -> HandledErrorContexts {
    [(name.to_owned(), serde_json::from_value(context).unwrap())]
        .into_iter()
        .collect()
}

fn host_memory() -> Value {
    json!({
        "ts": "2026-01-01T00:00:00.000Z",
        "platform": "win32",
        "commitLimitBytes": 4096,
        "commitRemainingBytes": null,
        "physicalTotalBytes": 2048,
        "physicalFreeBytes": 1024,
        "physicalAvailableBytes": null,
    })
}

/// A report that makes a notice for the user.
fn crash_of_the_last_run() -> Value {
    json!({
        "level": "fatal",
        "contexts": { "native_crash": { "found_at_startup": true, "previous_run_exit": "abrupt" } },
    })
}

/// Uses every call, and says what the two that answer said.
fn use_everything(world: &World) -> [bool; 2] {
    let reporting = &world.reporting;
    reporting.set_user("client");
    reporting.set_host_memory_census(tags([("census", "ok")]));
    let memory: HostMemorySample = serde_json::from_value(host_memory()).unwrap();
    reporting.set_host_memory(&memory);
    reporting.report_descriptor_table_high(tags([("descriptor_peak", "2048-4095")]));
    for outcome in [DialResult::Opened, DialResult::TimedOut] {
        reporting.add_relay_dial_breadcrumb(&RelayDialOutcome {
            dial_id: "0123456789abcdef".to_owned(),
            stack: "node",
            outcome,
        });
    }
    let handled = reporting.report_handled_error(&failure(), with_tags([("source", "pty")]));
    [
        handled,
        reporting.report_host_memory_census(tags([("census", "ok")])),
    ]
}

#[tokio::test(start_paused = true)]
async fn nothing_leaves_when_reporting_is_off() {
    let no_address = App {
        has_destination: false,
        ..App::default()
    };
    // Packaged, as a copy is that somebody built for themselves.
    let from_source = App {
        on_by_default: false,
        ..App::default()
    };
    for (app, telemetry, reporting) in [
        (App::default(), Some("0"), Some("1")),
        (App::default(), None, Some("false")),
        (from_source, None, None),
        (no_address, None, Some("1")),
    ] {
        let world = app.build();
        world.reporting.init(None, telemetry, reporting);
        assert!(!world.reporting.is_active());
        assert_eq!(use_everything(&world), [false, false]);
        world
            .reporting
            .on_sent(crash_of_the_last_run().as_object().unwrap(), Some(200));
        assert!(world.crash_notices.take().is_none());
        assert!(world.sink.started.lock().unwrap().is_empty());
        assert!(world.sink.captures().is_empty() && world.sink.others().is_empty());
    }

    let never_started = App::default().build();
    assert_eq!(use_everything(&never_started), [false, false]);
    assert!(never_started.sink.others().is_empty());

    // The only real one.
    assert!(!ErrorSinkOff.has_destination());
}

#[tokio::test(start_paused = true)]
async fn a_start_that_fails_leaves_reporting_off() {
    let world = App::default().build();
    world.sink.fails.store(true, Ordering::SeqCst);
    world.reporting.init(None, None, None);
    assert!(!world.reporting.is_active());
}

#[tokio::test(start_paused = true)]
async fn the_sdk_is_told_to_collect_nothing() {
    let world = started();
    assert_eq!(*world.sink.started.lock().unwrap(), [SDK_OPTIONS]);
    let expected = json!({
        "dataCollection": {
            "userInfo": false,
            "cookies": false,
            "httpHeaders": { "request": false, "response": false },
            "httpBodies": [],
            "urlQueryParams": false,
            "graphQL": { "document": false, "variables": false },
            "genAI": { "inputs": false, "outputs": false },
            "mcp": { "inputs": false, "outputs": false },
            "databaseQueryData": false,
            "queues": false,
            "stackFrameVariables": false,
        },
        "attachStacktrace": false,
        "replacedIntegrations": ["MainProcessSession", "ElectronBreadcrumbs"],
    });
    assert_eq!(serde_json::to_value(SDK_OPTIONS).unwrap(), expected);
}

#[test]
fn messages_that_are_never_sent() {
    for (message, is_ignored) in [
        ("EPIPE: broken pipe, write", true),
        ("EAGAIN: resource temporarily unavailable, write", true),
        ("EPIPE: broken pipe\n, write", false),
        ("EPIPE: \nEPIPE: broken pipe, write", true),
        ("EPIPE, write", false),
        ("write EPIPE", true),
        ("write EAGAIN", true),
        ("connect EPIPE 127.0.0.1:5432", false),
        ("'Utility' process exited with 'abnormal-exit'", true),
        ("'renderer' process exited with 'crashed'", false),
        ("'browser-guest' process exited with 'abnormal-exit'", true),
        (
            "'artifact-viewer' process exited with 'abnormal-exit'",
            true,
        ),
        ("'GPU' process exited with 'abnormal-exit'", true),
        ("'GPU' process exited with 'launch-failed'", false),
        ("'GPU' process exited with 'crashed'", false),
        (
            "GPU process exited repeatedly (reason abnormal-exit, exit code 1)",
            false,
        ),
        (
            "ruby: trying to pop an empty stack in rule: (unknown)\n\n    at kw",
            true,
        ),
        ("TypeError: cannot read properties of undefined", false),
        ("Error invoking remote method 'x:y': Error: boom", true),
        (
            "Error invoking remote method 'x:y': Error: No handler registered for 'x:y'",
            false,
        ),
    ] {
        assert_eq!(is_ignored_error(message), is_ignored, "{message}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_error_goes_out_with_its_tags_and_contexts() {
    let world = started();
    let error = failure();
    assert!(
        world
            .reporting
            .report_handled_error(&error, with_tags([("source", "pty")]))
    );
    let details = ReportDetails {
        contexts: contexts("utility_process", json!({ "exitCode": 1 })),
        level: ReportLevel::Warning,
        fingerprint: Some(vec!["mine".to_owned()]),
        ..with_tags([("source", "utility_process")])
    };
    world.reporting.report_handled_error(&failure(), details);
    let text = Caught::new(
        serde_json::from_value(json!({ "message": "a thrown text" })).unwrap(),
        None,
    );
    world
        .reporting
        .report_handled_error(&text, ReportDetails::default());

    let captures = world.sink.captures();
    let Captured::Error(sent) = &captures[0].what else {
        panic!("not an error");
    };
    assert!(sent.is_same(&error));
    assert_eq!(captures[0].tags, tags([("source", "pty")]));
    assert_eq!(captures[0].level, CaptureLevel::Error);
    assert!(captures[0].contexts.is_empty() && captures[0].fingerprint.is_none());
    assert_eq!(captures[1].level, CaptureLevel::Warning);
    assert_eq!(captures[1].contexts["utility_process"]["exitCode"], 1);
    assert_eq!(captures[1].fingerprint.as_deref().unwrap(), ["mine"]);
    let Captured::Error(sent) = &captures[2].what else {
        panic!("not an error");
    };
    assert_eq!(sent.error().name.as_deref(), Some("Error"));
    assert_eq!(sent.error().message, "a thrown text");
}

#[tokio::test(start_paused = true)]
async fn a_report_that_was_not_taken_says_so() {
    let world = started();
    let setup = Facts {
        is_user_configuration: true,
        ..failure().facts().clone()
    };
    let refused = Caught::new(setup, None);
    assert!(
        !world
            .reporting
            .report_handled_error(&refused, ReportDetails::default())
    );
    world.sink.fails.store(true, Ordering::SeqCst);
    assert_eq!(use_everything(&world), [false, false]);
    assert!(world.sink.captures().is_empty());
}

#[tokio::test(start_paused = true)]
async fn messages_and_what_later_reports_carry() {
    let world = started();
    assert_eq!(use_everything(&world), [true, true]);
    let captures = world.sink.captures();
    let messages: Vec<Value> = captures
        .iter()
        .filter_map(|capture| match &capture.what {
            Captured::Message(message) => Some(json!([
                message,
                capture.level,
                capture.tags,
                capture.fingerprint,
                capture.contexts
            ])),
            Captured::Error(_) => None,
        })
        .collect();
    let expected = [
        json!([
            "Main process descriptor table high",
            "info",
            { "descriptor_peak": "2048-4095" },
            ["descriptor-table-high"],
            {},
        ]),
        json!([
            "Host memory census at low commit",
            "info",
            { "census": "ok" },
            ["host-memory-census"],
            {},
        ]),
    ];
    assert_eq!(messages, expected);
    let dial = |level: &str, outcome: DialResult| {
        json!([
            "mobile-bridge.relay-dial",
            level,
            { "relay_dial_id": "0123456789abcdef", "stack": "node", "outcome": outcome },
        ])
    };
    let expected = [
        json!(["user", "client"]),
        json!(["host_memory_census", { "census": "ok" }]),
        json!(["host_memory", host_memory()]),
        dial("info", DialResult::Opened),
        dial("warning", DialResult::TimedOut),
    ];
    assert_eq!(world.sink.others(), expected);

    let crash = crash_of_the_last_run();
    world
        .reporting
        .on_sent(crash.as_object().unwrap(), Some(200));
    // Which events make a notice is the holder's to say, and recorded with it.
    let direct = CrashNoticeHolder::new(PausedClock::start());
    direct.on_sent_event(crash.as_object().unwrap(), Some(200));
    let notice = world.crash_notices.take();
    assert!(notice.is_some());
    assert_eq!(notice, direct.take());
}

#[tokio::test(start_paused = true)]
async fn a_report_of_too_many_open_files_says_what_is_open() {
    let too_many = || with_tags([("source", "config"), ("errno", "EMFILE")]);
    let world = started();
    let locked: Tags = tags([("pty_host_held", "no")]);
    world
        .reporting
        .set_sqlite_busy_source(Some(Arc::new(move || Ok(locked.clone()))));
    world.reporting.report_handled_error(&failure(), too_many());
    world
        .reporting
        .report_handled_error(&failure(), with_tags([("errno", "ENOSPC")]));
    let captures = world.sink.captures();
    let table = json!({ "descriptor_table": { "at_report": "2048-4095" } });
    assert_eq!(serde_json::to_value(&captures[0].contexts).unwrap(), table);
    assert!(captures[1].contexts.is_empty());

    let app = App {
        surroundings: FakeSurroundings {
            kinds: Some(tags([("source", "fresh")])),
            ..FakeSurroundings::default()
        },
        platform: Platform::Linux,
        ..App::default()
    };
    let world = app.started();
    world.reporting.report_handled_error(&failure(), too_many());
    world.reporting.report_descriptor_table_high(Tags::new());
    let captures = world.sink.captures();
    let names: Vec<&String> = captures[0].contexts.keys().collect();
    assert_eq!(names, ["descriptor_table", "descriptor_kinds"]);
    let kinds = json!({ "descriptor_kinds": { "source": "fresh" } });
    assert_eq!(serde_json::to_value(&captures[1].contexts).unwrap(), kinds);
}

#[tokio::test(start_paused = true)]
async fn a_report_of_a_locked_database_waits_for_who_held_it() {
    let world = started();
    let window = Arc::new(FakeWindow(AtomicBool::new(true)));
    world
        .run_state
        .set_source(Some(Arc::clone(&window) as Arc<dyn RunStateSource>));
    let busy = || with_tags([("source", "metrics_snapshot"), ("errno", "SQLITE_BUSY")]);
    let report = |details| world.reporting.report_handled_error(&failure(), details);
    let held = Arc::new(Mutex::new("none"));
    let holder = Arc::clone(&held);
    let source = move || Ok(tags([("retrieval_longest_hold", *holder.lock().unwrap())]));
    world
        .reporting
        .set_sqlite_busy_source(Some(Arc::new(source)));

    assert!(report(busy()));
    let mut own_window = busy();
    own_window
        .tags
        .insert("main_window".to_owned(), "caller_value".to_owned());
    assert!(report(own_window));
    wait(2_000, 1_000).await;
    window.0.store(false, Ordering::SeqCst);
    *held.lock().unwrap() = "5-10s";
    wait(SQLITE_BUSY_REPORT_DELAY_MS - 2_001, 1_000).await;
    assert!(world.sink.captures().is_empty());
    wait(1, 1).await;
    let captures = world.sink.captures();
    assert_eq!(captures.len(), 2);
    let sent = &captures[0].tags;
    assert_eq!(sent["main_window"], "visible");
    assert_eq!(sent["app_focused"], "yes");
    assert_eq!(sent["source"], "metrics_snapshot");
    let holders = json!({ "sqlite_busy": { "retrieval_longest_hold": "5-10s" } });
    assert_eq!(
        serde_json::to_value(&captures[0].contexts).unwrap(),
        holders
    );
    assert_eq!(captures[1].tags["main_window"], "caller_value");

    // At once, for the database every project shares.
    let global = with_tags([("database", "global"), ("errno", "SQLITE_BUSY")]);
    assert!(report(global));
    let captures = world.sink.captures();
    assert_eq!(captures.len(), 3);
    assert!(!captures[2].tags.contains_key("main_window"));
    assert_eq!(
        captures[2].contexts["sqlite_busy"]["retrieval_longest_hold"],
        "5-10s"
    );
}

#[tokio::test(start_paused = true)]
async fn a_report_of_a_locked_database_goes_without_its_holder() {
    let world = started();
    let busy = || with_tags([("errno", "SQLITE_BUSY")]);
    for source in [None, Some(Arc::new(|| Err("transport gone".into())) as _)] {
        world.reporting.set_sqlite_busy_source(source);
        assert!(world.reporting.report_handled_error(&failure(), busy()));
        wait(SQLITE_BUSY_REPORT_DELAY_MS, 1_000).await;
    }
    let captures = world.sink.captures();
    assert_eq!(captures.len(), 2);
    assert!(captures.iter().all(|capture| capture.contexts.is_empty()));
}

fn attachments(recorded: &Value) -> Vec<Attachment> {
    let recorded = recorded.as_array().map(Vec::as_slice).unwrap_or_default();
    let text = |value: &Value| value.as_str().map(str::to_owned);
    recorded
        .iter()
        .map(|attachment| Attachment {
            attachment_type: text(&attachment["attachmentType"]),
            filename: text(&attachment["filename"]).unwrap(),
            data: AttachmentData::Text(text(&attachment["data"]).unwrap()),
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn reports_on_their_way_out() {
    for case in cases("before-send-event") {
        let app = App {
            surroundings: FakeSurroundings {
                project_roots: vec!["D:\\work\\client-app".to_owned()],
                ..FakeSurroundings::default()
            },
            ..App::default()
        };
        let world = app.started();
        let mut attached = attachments(&case.argument(1));
        let sent = world.reporting.before_send(case.argument(0), &mut attached);
        let left: Vec<String> = attached
            .into_iter()
            .map(|attachment| attachment.filename)
            .collect();
        case.assert_returns(&json!({ "sent": sent, "attachments": left }));
    }
}

#[tokio::test(start_paused = true)]
async fn a_failed_gpu_start_is_dropped_only_while_quitting() {
    let world = started();
    let event = |reason: &str| -> ErrorEvent {
        let message = format!("'GPU' process exited with '{reason}'");
        serde_json::from_value(json!({ "message": message })).unwrap()
    };
    let is_sent = |reason: &str| {
        let sent = world.reporting.before_send(event(reason), &mut Vec::new());
        sent.is_some()
    };
    assert!(is_sent("launch-failed"));
    world.surroundings.quits.store(true, Ordering::SeqCst);
    assert!(!is_sent("launch-failed"));
    assert!(is_sent("crashed"));
}

fn dump(packed: &Value) -> Vec<u8> {
    let mut dump = STANDARD.decode(packed["start"].as_str().unwrap()).unwrap();
    dump.resize(
        usize::try_from(packed["length"].as_u64().unwrap()).unwrap(),
        0,
    );
    dump
}

fn attached(kind: Option<&str>, filename: &str, data: Vec<u8>) -> Attachment {
    Attachment {
        attachment_type: kind.map(str::to_owned),
        filename: filename.to_owned(),
        data: AttachmentData::Bytes(data),
    }
}

/// Where the app would have to run from for the original to see the recorded folder and name.
fn executable(recorded: &Value) -> Option<(Platform, String, bool)> {
    let root = recorded["installRoot"].as_str().unwrap();
    let name = recorded["appExecutableName"].as_str().unwrap();
    let platform = match recorded["caseInsensitivePaths"].as_bool().unwrap() {
        true if root.contains('\\') && !root.ends_with('\\') => Platform::Windows,
        false if root.ends_with("/Contents") => Platform::MacOs,
        false if root.starts_with('/') => Platform::Linux,
        _ => return None,
    };
    let file = if name.is_empty() { "Electron" } else { name };
    let path = match platform {
        Platform::Windows => format!("{root}\\{file}"),
        Platform::MacOs => format!("{root}/MacOS/{file}"),
        Platform::Linux => format!("{root}/{file}"),
    };
    Some((platform, path, !name.is_empty()))
}

/// The corrections themselves are recorded in `native_crash.rs`. This is what they are given, and what
/// happens to the dump.
#[tokio::test(start_paused = true)]
async fn the_dump_of_another_program_stays_here() {
    let mut owners = [0, 0];
    for case in cases("correct-native-crash-event") {
        let recorded: Value = case.argument(2);
        let version = &recorded["appVersion"];
        let mut event: ErrorEvent = case.argument(0);
        event.retain(|_, value| !value.is_null());
        let Some((platform, executable_path, is_packaged)) = executable(&recorded) else {
            continue;
        };
        if version != "0.39.0" || is_guest_page_crash_event(&event) {
            continue;
        }
        let previous_run = recorded["previousRun"].as_object().map(|run| PreviousRun {
            uptime_seconds: Number::new(run["uptimeSeconds"].as_f64().unwrap()),
            exit: RunExit::from_text(run["exit"].as_str().unwrap()).unwrap(),
            last_alive_at: run["lastAliveAt"].as_str().map(str::to_owned),
            quit_by: run
                .get("quitBy")
                .and_then(Value::as_str)
                .and_then(QuitBy::from_text),
        });
        let dump = dump(&case.argument(1));
        let context = NativeCrashContext {
            install_root: recorded["installRoot"].as_str().unwrap().to_owned(),
            app_executable_name: recorded["appExecutableName"].as_str().unwrap().to_owned(),
            app_version: "0.39.0".to_owned(),
            case_insensitive_paths: platform == Platform::Windows,
            previous_run: previous_run.clone(),
            shutting_down: recorded["shuttingDown"].as_bool().unwrap(),
            hard_shutdown_deadline_ms: DEADLINE,
        };
        let mut expected = event.clone();
        restore_own_renderer_process_tag(&mut expected);
        let owner = correct_native_crash_event(
            &mut expected,
            read_minidump_identity(&dump).as_ref(),
            &context,
        );

        let app = App {
            platform,
            executable_path,
            is_packaged,
            home_directory: "",
            ..App::default()
        };
        let world = app.build();
        world.reporting.init(previous_run, None, Some("1"));
        world
            .surroundings
            .quits
            .store(context.shutting_down, Ordering::SeqCst);
        let minidump = Some("event.minidump");
        let mut attachments = vec![
            attached(None, "view-hierarchy.json", vec![1]),
            attached(minidump, "crash.dmp", dump),
            attached(Some("event.screenshot"), "screenshot.png", vec![2]),
            attached(minidump, "crash-2.dmp", vec![3]),
        ];
        let sent = world.reporting.before_send(event, &mut attachments);
        assert_eq!(sent.unwrap(), expected);
        let left = attachments.len();
        assert_eq!(
            left,
            if owner == NativeCrashOwner::Foreign {
                2
            } else {
                4
            }
        );
        owners[usize::from(owner == NativeCrashOwner::Foreign)] += 1;
    }
    assert!(owners[0] > 20 && owners[1] > 20, "{owners:?}");
}

#[tokio::test(start_paused = true)]
async fn a_warning_about_another_program_has_no_folders_of_the_user() {
    let recorded = cases("correct-native-crash-event");
    let foreign = &recorded[7];
    let world = started();
    let event = json!({
        "level": "fatal",
        "tags": { "working_directory": "C:\\Users\\dev\\project" },
        "contexts": { "app": { "app_path": "C:\\Users\\dev\\project" } },
    });
    let mut dumps = vec![attached(
        Some("event.minidump"),
        "crash.dmp",
        dump(&foreign.argument(1)),
    )];
    let event = serde_json::from_value(event).unwrap();
    let sent = world.reporting.before_send(event, &mut dumps).unwrap();
    assert_eq!(sent["level"], "warning");
    assert_eq!(sent["tags"]["working_directory"], "~\\project");
    assert_eq!(sent["contexts"]["app"]["app_path"], "~\\project");
    assert!(dumps.is_empty());
    assert_eq!(
        world.reporting.redact_text("in C:\\Users\\dev\\x"),
        "in ~\\x"
    );
}

/// A build with no address starts and takes what it is told, so no part of the app hears of a failure.
#[test]
fn a_build_with_no_address_takes_everything_and_fails_nowhere() {
    let sink = ErrorSinkOff;
    assert!(sink.start(&SDK_OPTIONS).is_ok());
    sink.set_user("client");
    sink.set_context("host", Map::new());
    sink.add_breadcrumb(Breadcrumb::default());
    let capture = Capture {
        what: Captured::Message("a failure".to_owned()),
        level: CaptureLevel::Error,
        tags: Tags::default(),
        contexts: HandledErrorContexts::default(),
        fingerprint: None,
    };
    assert!(sink.capture(capture).is_ok());
}

/// The one who reports a failure reads what it wrapped from the error itself.
#[test]
fn a_caught_error_names_what_it_wrapped() {
    let cause = Caught::named("Error", "disk I/O error");
    let outer = Caught::new(Facts::default(), Some(cause));
    let source = std::error::Error::source(&outer).unwrap();
    assert_eq!(source.to_string(), "disk I/O error");
    let alone = Caught::named("Error", "alone");
    assert!(std::error::Error::source(&alone).is_none());
}
