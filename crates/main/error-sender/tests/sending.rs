//! What arrives at the server, for each way a report is made.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};

use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_analytics::analytics::crash_notice::CrashNoticeHolder;
use kangentic_analytics::analytics::error_reporting::{
    Capture, CaptureLevel, Captured, DialResult, ErrorReporting, ErrorSink as _, RelayDialOutcome,
    ReportSurroundings, ReportedApp, SDK_OPTIONS,
};
use kangentic_analytics::analytics::focus_clock::FocusClock;
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports, ReportDetails, ReportLevel,
};
use kangentic_analytics::analytics::run_state::{MachineReadings, RunState, Tags};
use kangentic_analytics::analytics::run_uptime::{QuitBy, RunUptime};
use kangentic_analytics::outside::{Platform, SystemClock, SystemFiles};
use kangentic_crash_reports::{Build, Frame, Kind, Module, Place, ProgramName, Record, Spool};
use kangentic_error_sender::{
    GonePage, Pace, PageError, PageFailure, Seen, Sender, Setup, System, as_of,
};
use kangentic_shared_content::error_reporting::breadcrumbs::Breadcrumb;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use sentry::Envelope;
use sentry::protocol::{Attachment, EnvelopeItem, Event, Level};
use sentry::protocol::{Context, DebugImage};
use tokio::runtime::Runtime;

use crate::stand_in::StandIn;

/// Stands for whatever belongs to the user.
const MARKER: &str = "zebra-marker";
const IN_TIME: Duration = Duration::from_secs(20);
/// The number of the page that the build came with.
const PAGE: &str = "97fc4a09-146d-afeb-b877-5741db7e17e1";

struct Quiet;

impl ReportSurroundings for Quiet {
    fn is_shutting_down(&self) -> bool {
        false
    }

    fn descriptor_table(&self) -> Tags {
        Tags::new()
    }

    fn descriptor_kinds(&self) -> Option<Tags> {
        None
    }

    fn project_roots(&self) -> Vec<String> {
        Vec::new()
    }
}

impl MachineReadings for Quiet {
    fn since_wake_bucket(&self, _now: i64) -> String {
        "none".to_owned()
    }

    fn cpu_speed_limit_bucket(&self) -> String {
        "unknown".to_owned()
    }
}

/// One run of the core.
struct Run {
    sender: Sender,
    reporting: ErrorReporting,
    spool: Spool,
    _runtime: Runtime,
}

fn build(version: &str) -> Build {
    Build {
        version: version.to_owned(),
        commit: Some("a1b2c3".to_owned()),
    }
}

impl Run {
    fn new(server: &StandIn, folder: &Path) -> Self {
        Self::with(server, folder, |_| {})
    }

    /// `change` is what is another in this build.
    fn with(server: &StandIn, folder: &Path, change: impl FnOnce(&mut Setup)) -> Self {
        let runtime = Runtime::new().unwrap();
        let spool = Spool::in_data_folder(folder);
        let mut setup = Setup {
            address: server.address(),
            app_name: "Kangentic".to_owned(),
            build: build("0.75.0"),
            is_packaged: true,
            system: System {
                name: "Windows".to_owned(),
                version: "10.0.26100".to_owned(),
                processor: "x86_64".to_owned(),
            },
            started_at: Record::new(ProgramName::Core, build("0.75.0"), Kind::TooMany).at,
            spool: spool.clone(),
            page: Some(PAGE.to_owned()),
            pace: Pace::default(),
        };
        change(&mut setup);
        let sender = Sender::new(setup).unwrap();
        let app = ReportedApp {
            platform: Platform::Windows,
            executable_path: "app/program/kangentic.exe".to_owned(),
            version: "0.75.0".to_owned(),
            is_packaged: true,
            home_directory: "C:\\Users\\dev".to_owned(),
            hard_shutdown_deadline_ms: 6000,
            sqlite_busy_report_delay: Duration::from_secs(10),
            folder_patterns: Box::new(|_, _| None),
        };
        let uptime = Arc::new(RunUptime::new(
            Arc::new(SystemFiles),
            Box::new(|_, _| Err(io::ErrorKind::Unsupported.into())),
            Box::new(|| QuitBy::User),
        ));
        let state = RunState::new(Arc::new(FocusClock::default()), uptime, Box::new(Quiet));
        let clock = Arc::new(SystemClock);
        let reporting = ErrorReporting::new(
            app,
            Arc::new(sender.clone()),
            Arc::new(Quiet),
            Arc::new(state),
            Arc::new(CrashNoticeHolder::new(clock.clone())),
            clock,
            runtime.handle().clone(),
        );
        sender.report_through(reporting.clone());
        Self {
            sender,
            reporting,
            spool,
            _runtime: runtime,
        }
    }

    fn started(server: &StandIn, folder: &Path) -> Self {
        Self::new(server, folder).begin()
    }

    fn begin(self) -> Self {
        let run = self;
        run.reporting.init(None, None, None);
        run.reporting.set_user("client-1");
        run.settle();
        run
    }

    fn settle(&self) {
        assert!(self.sender.flush(IN_TIME));
    }
}

/// What the server got, each with its dump or other file.
fn arrived(server: &StandIn) -> Vec<(Event<'static>, Vec<Attachment>)> {
    let read = |body: Vec<u8>| {
        let (mut event, mut files) = (None, Vec::new());
        for item in Envelope::from_slice(&body).unwrap().into_items() {
            match item {
                EnvelopeItem::Event(found) => event = Some(*found),
                EnvelopeItem::Attachment(file) => files.push(file),
                other => assert_eq!(format!("{other:?}"), "an event or a file"),
            }
        }
        (event.unwrap(), files)
    };
    let requests = server.requests().into_iter();
    requests.map(|request| read(request.body)).collect()
}

fn wait_until(what: &str, is_so: impl Fn() -> bool) {
    let since = Instant::now();
    while !is_so() {
        assert!(since.elapsed() < IN_TIME, "never: {what}");
        sleep(Duration::from_millis(10));
    }
}

fn files_in(folder: &Path) -> usize {
    let spool = Spool::in_data_folder(folder);
    fs::read_dir(spool.folder()).map_or(0, Iterator::count)
}

fn tag<'event>(event: &'event Event<'static>, name: &str) -> Option<&'event str> {
    event.tags.get(name).map(String::as_str)
}

/// A panic of the search worker, in a run before this one.
fn panic_of_a_worker() -> Record {
    let place = Place {
        file: "crates/main/retrieval/index/src/lib.rs".to_owned(),
        line: 12,
        column: 5,
    };
    let kind = Kind::Panic {
        place: Some(place),
        ended_program: false,
    };
    let mut record = Record::new(ProgramName::SearchWorker, build("0.74.0"), kind);
    record.at -= 60_000;
    record.thread = Some("indexer".to_owned());
    record.frames = [0x1_4000_1234, 0x1_4000_5678]
        .map(|address| Frame {
            address,
            module: Some(0),
        })
        .to_vec();
    record.modules = vec![Module {
        name: "kangentic.exe".to_owned(),
        base: 0x1_4000_0000,
        size: 0x10_0000,
        debug_id: Some("dfb8e43a-f242-3d73-a453-aeb6a777ef75-1".to_owned()),
        code_id: None,
    }];
    record
}

#[test]
fn a_failure_that_was_caught_arrives_with_its_place_and_part() {
    let (server, folder) = (StandIn::start(), tempfile::tempdir().unwrap());
    let run = Run::started(&server, folder.path());
    let cause = Caught::named("GitError", &format!("fatal: {MARKER} is no branch"));
    let facts = Facts::default();
    let facts = Facts {
        error: CaughtError {
            name: Some("TypeError".to_owned()),
            message: format!("could not open {MARKER}"),
            ..facts.error
        },
        ..facts
    };
    let error = Caught::new(facts, Some(cause));
    let reporter = ChokepointReporter::new("git", Arc::new(run.reporting.clone()));
    assert!(reporter.report(&error, ChokepointDetails::default()));
    run.settle();

    let request = server.requests().remove(0);
    assert!(request.head.starts_with("POST /api/42/envelope/ HTTP/1.1"));
    let head = request.head.to_ascii_lowercase();
    assert!(head.contains("sentry_key=0123456789abcdef"), "{head}");
    assert!(!String::from_utf8_lossy(&request.body).contains(MARKER));

    let (event, files) = arrived(&server).remove(0);
    let thrown = event.exception.values.last().unwrap();
    assert_eq!(
        thrown.value.as_deref(),
        Some("Handled git failure: TypeError")
    );
    let frame = thrown.stacktrace.as_ref().unwrap().frames.last().unwrap();
    assert!(
        frame
            .filename
            .as_deref()
            .unwrap()
            .contains("error-sender/tests/sending.rs")
    );
    assert_eq!(event.level, Level::Error);
    assert_eq!(event.release.as_deref(), Some("Kangentic@0.75.0"));
    assert_eq!(event.environment.as_deref(), Some("production"));
    assert_eq!(event.user.unwrap().id.as_deref(), Some("client-1"));
    assert_eq!(event.server_name, None, "the name of the computer");
    let tags = &event.tags;
    let expected = [
        ("source", "git"),
        ("program", ProgramName::Core.name()),
        ("part", "main/error-sender"),
        ("commit", "a1b2c3"),
    ];
    for (name, value) in expected {
        assert_eq!(
            tags.get(name).map(String::as_str),
            Some(value),
            "{name}: {tags:?}"
        );
    }
    assert!(matches!(event.contexts.get("os"), Some(Context::Os(_))));
    assert!(files.is_empty());
}

/// Some places of the original hand over the message of the system or of a host as it is.
#[test]
fn a_message_that_is_not_the_apps_own_stays_here() {
    let (server, folder) = (StandIn::start(), tempfile::tempdir().unwrap());
    let run = Run::started(&server, folder.path());
    let details = ReportDetails {
        tags: [("source", "spawn"), ("errno", MARKER)]
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .into(),
        ..ReportDetails::default()
    };
    let error = Caught::named("SpawnError", &format!("ssh: {MARKER} said no"));
    assert!(run.reporting.report_handled_error(&error, details));
    run.settle();
    let (event, _) = arrived(&server).remove(0);
    let thrown = event.exception.values.last().unwrap();
    assert_eq!(
        thrown.value.as_deref(),
        Some("Handled spawn failure: SpawnError")
    );
    assert_eq!(tag(&event, "errno"), Some("other"));
    for request in server.requests() {
        assert!(!String::from_utf8_lossy(&request.body).contains(MARKER));
    }
}

#[test]
fn a_panic_of_another_program_arrives_once_with_its_stack() {
    let (server, folder) = (StandIn::start(), tempfile::tempdir().unwrap());
    let record = panic_of_a_worker();
    Spool::in_data_folder(folder.path()).keep(&record).unwrap();
    for _ in 0..2 {
        Run::started(&server, folder.path());
    }
    let mut all = arrived(&server);
    assert_eq!((all.len(), files_in(folder.path())), (1, 0));
    let (event, _) = all.remove(0);
    assert_eq!(event.event_id, record.id);
    assert_eq!(event.level, Level::Error, "the program went on");
    assert_eq!(
        event.release.as_deref(),
        Some("Kangentic@0.74.0"),
        "of that run"
    );
    assert_eq!(
        tag(&event, "program"),
        Some(ProgramName::SearchWorker.name())
    );
    assert_eq!(tag(&event, "part"), Some("main/retrieval/index"));
    assert_eq!(tag(&event, "thread"), Some("indexer"));
    assert_eq!(tag(&event, "since_wake"), None, "that is about this run");
    let panic = event.exception.values.last().unwrap();
    assert_eq!(
        panic.value.as_deref(),
        Some("Panicked at crates/main/retrieval/index/src/lib.rs:12")
    );
    let frames = &panic.stacktrace.as_ref().unwrap().frames;
    let addresses: Vec<_> = frames
        .iter()
        .map(|frame| frame.instruction_addr.unwrap().0)
        .collect();
    assert_eq!(
        addresses,
        [0x1_4000_5678, 0x1_4000_1234],
        "the innermost last"
    );
    assert_eq!(event.debug_meta.images.len(), 1);
}

#[test]
fn a_crash_below_rust_arrives_with_its_dump() {
    let (server, folder) = (StandIn::start(), tempfile::tempdir().unwrap());
    let run = Run::started(&server, folder.path());
    let kind = Kind::Native {
        code: 0xc000_0005,
        has_dump: true,
    };
    let record = Record::new(ProgramName::Terminals, build("0.75.0"), kind);
    run.spool.keep_with_dump(&record, b"MDMP").unwrap();
    run.sender.look_at_records();
    run.settle();
    let mut all = arrived(&server);
    assert_eq!(all.len(), 1);
    let (event, files) = all.remove(0);
    assert_eq!(event.level, Level::Fatal);
    assert_eq!(tag(&event, "program"), Some(ProgramName::Terminals.name()));
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].buffer, b"MDMP");
    assert_eq!(files[0].ty.as_ref().unwrap().as_str(), "event.minidump");
    assert_eq!(tag(&event, "exit.code"), Some("0xc0000005"));
    assert_eq!(files_in(folder.path()), 0);
}

#[test]
fn two_dumps_of_one_run_are_two_reports() {
    let (server, folder) = (StandIn::start(), tempfile::tempdir().unwrap());
    let run = Run::started(&server, folder.path());
    for code in [0xc000_0005, 0xc000_00fd] {
        let kind = Kind::Native {
            code,
            has_dump: true,
        };
        let record = Record::new(ProgramName::Terminals, build("0.75.0"), kind);
        run.spool.keep_with_dump(&record, b"MDMP").unwrap();
        run.sender.look_at_records();
        run.settle();
    }
    let all = arrived(&server);
    assert_eq!(all.len(), 2);
    assert!(all.iter().all(|(_, files)| files.len() == 1));
}

#[test]
fn a_program_that_ended_without_a_word_is_named_with_its_code() {
    let (server, folder) = (StandIn::start(), tempfile::tempdir().unwrap());
    let run = Run::started(&server, folder.path());
    let kind = Kind::Exit { code: 0xc000_0409 };
    let record = Record::new(ProgramName::Terminals, build("0.75.0"), kind);
    run.spool.keep(&record).unwrap();
    run.sender.look_at_records();
    run.settle();
    let (event, _) = arrived(&server).remove(0);
    let expected = format!(
        "The program {} ended with code 0xc0000409",
        ProgramName::Terminals.name()
    );
    assert_eq!(event.message, Some(expected));
}

#[test]
fn what_nobody_caught_in_the_page_arrives_without_its_words() {
    let (server, folder) = (StandIn::start(), tempfile::tempdir().unwrap());
    let run = Run::started(&server, folder.path());
    let error = |message: String| CaughtError {
        name: Some("Error".to_owned()),
        message,
        stack: Some(
            "Error\n    at http://127.0.0.1:81/app_bg.wasm:wasm-function[7]:0x1f2".to_owned(),
        ),
        ..Facts::default().error
    };
    let place = Place {
        file: "crates/app/src/screen/app.rs".to_owned(),
        line: 7,
        column: 1,
    };
    for (message, how) in [
        (format!("no {MARKER}"), PageFailure::Uncaught),
        (
            "Handled render failure: TypeError".to_owned(),
            PageFailure::Caught,
        ),
        (format!("panicked: {MARKER}"), PageFailure::Panicked(place)),
    ] {
        run.sender.report(Seen::PageError(Box::new(PageError {
            error: error(message),
            how,
            tags: Tags::new(),
            contexts: ReportDetails::default().contexts,
            fingerprint: None,
        })));
    }
    for (process, reason) in [
        ("renderer", "launch-failed"),
        ("browser-guest", "oom"),
        ("browser-guest", "abnormal-exit"),
        ("artifact-viewer", "crashed"),
    ] {
        run.sender.report(Seen::GonePage(GonePage {
            process,
            reason,
            code: Some(5),
        }));
    }
    run.settle();
    let all = arrived(&server);
    let value = |at: usize| all[at].0.exception.values[0].value.as_deref();
    assert_eq!(value(0), Some("An error in the page that nothing caught"));
    assert_eq!(value(1), Some("Handled render failure: TypeError"));
    let panic = &all[2].0;
    assert_eq!(value(2), Some("Panicked at crates/app/src/screen/app.rs:7"));
    assert_eq!(panic.exception.values[0].ty, "Panic");
    assert_eq!(tag(panic, "part"), Some("app"));
    for (event, _) in &all[..3] {
        let frames = &event.exception.values[0]
            .stacktrace
            .as_ref()
            .unwrap()
            .frames;
        assert_eq!(frames[0].addr_mode.as_deref(), Some("rel:0"));
        let [DebugImage::Wasm(page)] = &event.debug_meta.images[..] else {
            panic!("{:?}", event.debug_meta);
        };
        assert_eq!(page.debug_id.to_string(), PAGE);
    }
    assert!(all[3].0.debug_meta.images.is_empty());
    let levels: Vec<_> = all[..3].iter().map(|(event, _)| event.level).collect();
    assert_eq!(levels, [Level::Error, Level::Error, Level::Fatal]);
    let gone: Vec<_> = all[3..]
        .iter()
        .map(|(event, _)| (event.message.as_deref().unwrap(), event.level))
        .collect();
    assert_eq!(
        gone,
        [
            (
                "'renderer' process exited with 'launch-failed'",
                Level::Fatal
            ),
            ("A Browser pane page crashed", Level::Warning),
            ("An artifact viewer page crashed", Level::Warning),
        ]
    );
    assert_eq!(*all[4].0.fingerprint, ["browser-guest-crash", "oom"]);
}

#[test]
fn a_thousand_times_is_one_report_and_its_count_comes_with_the_next_start() {
    let (server, folder) = (StandIn::start(), tempfile::tempdir().unwrap());
    let run = Run::started(&server, folder.path());
    let error = Caught::named("Error", "spawn failed");
    for _ in 0..1000 {
        run.reporting
            .report_handled_error(&error, ReportDetails::default());
        // The queue holds a thousand, and one is on its way.
        run.settle();
    }
    run.sender.end();
    assert_eq!(arrived(&server).len(), 1);
    Run::started(&server, folder.path());
    let all = arrived(&server);
    assert_eq!((all.len(), files_in(folder.path())), (2, 0));
    let (first, count) = (&all[0].0, &all[1].0);
    assert_eq!(tag(count, "repeated"), Some("999"));
    assert_ne!(first.event_id, count.event_id);
    assert_eq!(
        first.exception, count.exception,
        "the server puts them together"
    );
    assert_eq!(first.fingerprint, count.fingerprint);
}

#[test]
fn a_report_waits_on_the_disk_until_the_server_takes_it() {
    for answer in [
        "503 Service Unavailable",
        "429 Too Many Requests\r\nRetry-After: 60",
    ] {
        let (server, folder) = (StandIn::start(), tempfile::tempdir().unwrap());
        server.answer(answer);
        let run = Run::started(&server, folder.path());
        run.spool.keep(&panic_of_a_worker()).unwrap();
        // The second look finds it on its way.
        run.sender.look_at_records();
        run.sender.look_at_records();
        let error = Caught::named("Error", "spawn failed");
        run.reporting
            .report_handled_error(&error, ReportDetails::default());
        run.settle();
        assert_eq!(server.requests().len(), 1, "the second one waits: {answer}");
        assert_eq!(files_in(folder.path()), 2, "{answer}");
        server.answer("200 OK");
        Run::started(&server, folder.path());
        assert_eq!(
            (server.requests().len(), files_in(folder.path())),
            (3, 0),
            "{answer}"
        );
    }
}

#[test]
fn a_report_waits_on_the_disk_while_no_server_is_there() {
    let folder = tempfile::tempdir().unwrap();
    let server = StandIn::start();
    // Nobody listens on a port that was free a moment ago.
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    let nowhere = format!("http://0123456789abcdef@127.0.0.1:{port}/42");
    let run = Run::with(&server, folder.path(), |setup| setup.address = nowhere).begin();
    // More of them than the disk keeps. Each is of another kind.
    for number in 0..40 {
        let error = Caught::named(&format!("Error{number}"), "spawn failed");
        run.reporting
            .report_handled_error(&error, ReportDetails::default());
    }
    run.settle();
    assert_eq!(files_in(folder.path()), 30);
    Run::started(&server, folder.path());
    assert_eq!(
        (server.requests().len(), files_in(folder.path())),
        (30, 0),
        "the next start brings them to a server that is there"
    );
}

/// The core has a second for its end, and a server can take longer to answer than that.
#[test]
fn what_no_server_has_answered_at_the_end_goes_out_once_with_the_next_start() {
    let folder = tempfile::tempdir().unwrap();
    let server = StandIn::start();
    // The system takes the connection, and nobody reads from it.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = silent.local_addr().unwrap().port();
    let nowhere = format!("http://0123456789abcdef@127.0.0.1:{port}/42");
    let run = Run::with(&server, folder.path(), |setup| setup.address = nowhere).begin();
    run.spool.keep(&panic_of_a_worker()).unwrap();
    for name in ["FirstError", "SecondError", "ThirdError"] {
        let error = Caught::named(name, "spawn failed");
        run.reporting
            .report_handled_error(&error, ReportDetails::default());
    }
    run.sender.look_at_records();
    wait_until("the first one is on the disk", || {
        files_in(folder.path()) == 2
    });
    let since = Instant::now();
    run.sender.end();
    assert!(since.elapsed() < Duration::from_secs(5));
    assert_eq!(files_in(folder.path()), 4, "three reports and the record");
    // From here on nothing goes out, and what comes is kept.
    let late = Caught::named("LateError", "spawn failed");
    run.reporting
        .report_handled_error(&late, ReportDetails::default());
    run.settle();
    assert_eq!(files_in(folder.path()), 5);
    for _ in 0..2 {
        Run::started(&server, folder.path());
    }
    let all = arrived(&server);
    let numbers: std::collections::HashSet<_> =
        all.iter().map(|(event, _)| event.event_id).collect();
    assert_eq!(
        (all.len(), numbers.len(), files_in(folder.path())),
        (5, 5, 0)
    );
}

#[test]
fn a_report_that_was_not_taken_goes_out_later_in_the_same_run() {
    let (server, folder) = (StandIn::start(), tempfile::tempdir().unwrap());
    server.answer("408 Request Timeout");
    let run = Run::with(&server, folder.path(), |setup| {
        setup.pace.look_every = Duration::from_millis(100);
    })
    .begin();
    let error = Caught::named("Error", "spawn failed");
    run.reporting
        .report_handled_error(&error, ReportDetails::default());
    wait_until("it is tried again", || server.requests().len() > 1);
    assert_eq!(files_in(folder.path()), 1);
    server.answer("200 OK");
    wait_until("it is taken", || files_in(folder.path()) == 0);
}

#[test]
fn a_core_that_reports_all_the_time_still_looks_for_records() {
    let (server, folder) = (StandIn::start(), tempfile::tempdir().unwrap());
    let run = Run::with(&server, folder.path(), |setup| {
        setup.pace.look_every = Duration::from_millis(200);
    })
    .begin();
    run.spool.keep(&panic_of_a_worker()).unwrap();
    // Each comes sooner than the next look.
    wait_until("the record is found", || {
        let error = Caught::named("Error", "spawn failed");
        run.reporting
            .report_handled_error(&error, ReportDetails::default());
        !run.spool.has_any()
    });
}

/// A record is a file, and a file can be damaged. One that ends the sender would do so again at each start.
#[test]
fn a_damaged_record_ends_nothing() {
    // Times that no calendar has, at both ends.
    for time in [i64::MAX, i64::MIN] {
        let (server, folder) = (StandIn::start(), tempfile::tempdir().unwrap());
        let run = Run::started(&server, folder.path());
        let mut damaged = panic_of_a_worker();
        damaged.at = time;
        // And an address before the start of its own program.
        damaged.frames[0].address = 1;
        run.spool.keep(&damaged).unwrap();
        run.sender.look_at_records();
        wait_until("the damaged one is sent", || !run.spool.has_any());
        let error = Caught::named("Error", "spawn failed");
        assert!(
            run.reporting
                .report_handled_error(&error, ReportDetails::default())
        );
        run.settle();
        assert_eq!(arrived(&server).len(), 2);
    }
}

/// The hook writes the panic down before anybody knows what it does to the core.
#[test]
fn a_panic_that_ends_the_core_is_not_sent_as_one_it_got_over() {
    let (server, folder) = (StandIn::start(), tempfile::tempdir().unwrap());
    let run = Run::with(&server, folder.path(), |setup| {
        setup.pace.panic_settles = Duration::from_millis(500);
    })
    .begin();
    let panic = Kind::Panic {
        place: None,
        ended_program: false,
    };
    for is_the_end in [true, false] {
        let record = Record::new(ProgramName::Core, build("0.75.0"), panic.clone());
        run.spool.keep(&record).unwrap();
        run.sender.look_at_records();
        run.settle();
        assert!(run.spool.has_any(), "nobody knows yet");
        if is_the_end {
            assert!(run.spool.ended_by_panic(record.process_id));
        }
        // It looks again by itself.
        wait_until("it is sent", || !run.spool.has_any());
    }
    let levels: Vec<_> = arrived(&server)
        .iter()
        .map(|(event, _)| event.level)
        .collect();
    assert_eq!(levels, [Level::Fatal, Level::Error]);
}

/// 0.74.0 asks for the words of the error that was thrown, and not of those it wraps.
#[test]
fn an_error_that_says_nothing_about_the_app_is_dropped_by_its_own_words() {
    let (server, folder) = (StandIn::start(), tempfile::tempdir().unwrap());
    let run = Run::started(&server, folder.path());
    let report = |error: &Caught| {
        run.reporting
            .report_handled_error(error, ReportDetails::default());
    };
    for words in ["write EAGAIN", "write EPIPE", "EPIPE: broken pipe, write"] {
        report(&Caught::named("Error", words));
    }
    let page_error = |message: &str| {
        Seen::PageError(Box::new(PageError {
            error: CaughtError {
                name: Some("Error".to_owned()),
                message: message.to_owned(),
                ..CaughtError::default()
            },
            how: PageFailure::Caught,
            tags: Tags::new(),
            contexts: ReportDetails::default().contexts,
            fingerprint: None,
        }))
    };
    run.sender.report(page_error(
        "TextModel got disposed before DiffEditorWidget model got reset",
    ));
    let mut outer = Caught::named("SpawnError", "no").facts().clone();
    outer.error.stack = None;
    report(&Caught::new(
        outer,
        Some(Caught::named("Error", "write EPIPE")),
    ));
    run.settle();
    let all = arrived(&server);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].0.exception.last().unwrap().ty, "SpawnError");
}

#[test]
fn a_report_that_had_to_wait_says_when_it_happened() {
    let (server, folder) = (StandIn::start(), tempfile::tempdir().unwrap());
    let run = Run::started(&server, folder.path());
    let then = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let error = Caught::named("Error", "spawn failed");
    let gone = || {
        Seen::GonePage(GonePage {
            process: "renderer",
            reason: "crashed",
            code: None,
        })
    };
    as_of(then, || {
        run.reporting
            .report_handled_error(&error, ReportDetails::default());
        run.sender.report(gone());
    });
    let other = Caught::named("OtherError", "spawn failed");
    run.reporting
        .report_handled_error(&other, ReportDetails::default());
    run.settle();
    let all = arrived(&server);
    let times: Vec<_> = all
        .iter()
        .map(|(event, _)| event.timestamp == then)
        .collect();
    assert_eq!(times, [true, true, false]);
    let Some(Context::Other(crash)) = all[1].0.contexts.get("native_crash") else {
        panic!("{:?}", all[1].0.contexts);
    };
    assert_eq!(crash["crash_time"], "2023-11-14T22:13:20.000Z");
}

/// A program of this run still counts, so its number is not the last one.
#[test]
fn a_count_of_this_run_waits_for_the_next_start() {
    let (server, folder) = (StandIn::start(), tempfile::tempdir().unwrap());
    let run = Run::started(&server, folder.path());
    let kind = Kind::Exit { code: 3 };
    let mut count = Record::new(ProgramName::Terminals, build("0.75.0"), kind);
    count.count = 12;
    run.spool.keep_count(&count).unwrap();
    run.sender.look_at_records();
    run.settle();
    assert!(server.requests().is_empty() && run.spool.has_any());
    sleep(Duration::from_millis(5));
    Run::started(&server, folder.path());
    assert_eq!(tag(&arrived(&server)[0].0, "repeated"), Some("12"));
    assert!(!run.spool.has_any());
}

/// One report stands for all that are too many, and it is not the record's own.
#[test]
fn a_record_that_is_one_too_many_goes_out_with_the_next_start() {
    let (server, folder) = (StandIn::start(), tempfile::tempdir().unwrap());
    let run = Run::started(&server, folder.path());
    for number in 0..100 {
        let error = Caught::named(&format!("Error{number}"), "spawn failed");
        run.reporting
            .report_handled_error(&error, ReportDetails::default());
    }
    run.settle();
    let kind = Kind::Exit { code: 3 };
    let record = Record::new(ProgramName::Terminals, build("0.75.0"), kind);
    run.spool.keep(&record).unwrap();
    run.sender.look_at_records();
    run.settle();
    let all = arrived(&server);
    assert_eq!(all.len(), 101);
    let words = all[100].0.message.as_deref().unwrap();
    assert!(words.starts_with("More failures than this"), "{words}");
    assert_ne!(all[100].0.event_id, record.id);
    assert!(run.spool.has_any());
    sleep(Duration::from_millis(5));
    Run::started(&server, folder.path());
    let sent = arrived(&server);
    assert!(sent.iter().any(|(event, _)| event.event_id == record.id));
}

#[test]
fn a_record_that_came_again_in_one_run_is_counted_and_forgotten() {
    let (server, folder) = (StandIn::start(), tempfile::tempdir().unwrap());
    let run = Run::started(&server, folder.path());
    for _ in 0..3 {
        let record = Record::new(
            ProgramName::Terminals,
            build("0.75.0"),
            Kind::Exit { code: 3 },
        );
        run.spool.keep(&record).unwrap();
        run.sender.look_at_records();
        run.settle();
    }
    let all = arrived(&server);
    assert_eq!(
        (all.len(), files_in(folder.path())),
        (1, 1),
        "the records are gone, and the count waits"
    );
    let expected = format!(
        "The program {} ended with code 3",
        ProgramName::Terminals.name()
    );
    assert_eq!(all[0].0.message, Some(expected));
    run.sender.end();
    Run::started(&server, folder.path());
    let count = &arrived(&server)[1].0;
    assert_eq!(tag(count, "repeated"), Some("2"));
}

#[test]
fn each_kind_of_record_says_what_is_known() {
    let (server, folder) = (StandIn::start(), tempfile::tempdir().unwrap());
    let run = Run::started(&server, folder.path());
    let unknown_place = Kind::Panic {
        place: None,
        ended_program: true,
    };
    let no_dump = Kind::Native {
        code: 11,
        has_dump: false,
    };
    let mut expected = Vec::new();
    for (program, kind, words, level) in [
        (
            ProgramName::Core,
            unknown_place,
            "Panicked at an unknown place".to_owned(),
            Level::Fatal,
        ),
        (
            ProgramName::Terminals,
            no_dump,
            "The program terminals crashed with code 11".to_owned(),
            Level::Fatal,
        ),
        (
            ProgramName::SearchWorker,
            Kind::TooMany,
            "The program search-worker failed in more ways than are reported in one run".to_owned(),
            Level::Warning,
        ),
    ] {
        run.spool
            .keep(&Record::new(program, build("0.75.0"), kind))
            .unwrap();
        run.sender.look_at_records();
        run.settle();
        expected.push((program.name().to_owned(), words, level));
    }
    let found = arrived(&server).into_iter().map(|(event, _)| {
        let thrown = event.exception.values.first();
        let words = thrown.and_then(|thrown| thrown.value.clone());
        let words = words.or_else(|| event.message.clone()).unwrap();
        (
            tag(&event, "program").unwrap().to_owned(),
            words,
            event.level,
        )
    });
    assert_eq!(found.collect::<Vec<_>>(), expected);
}

/// The program that failed had time to count, and the core of the next start sends that.
#[test]
fn a_count_of_an_earlier_run_says_how_often() {
    let (server, folder) = (StandIn::start(), tempfile::tempdir().unwrap());
    let mut count = panic_of_a_worker();
    count.count = 12;
    let spool = Spool::in_data_folder(folder.path());
    spool.keep_count(&count).unwrap();
    Run::started(&server, folder.path());
    let (event, _) = arrived(&server).remove(0);
    assert_eq!(tag(&event, "repeated"), Some("12"));
}

#[test]
fn a_report_has_what_goes_with_it_and_the_errors_below_it() {
    let (server, folder) = (StandIn::start(), tempfile::tempdir().unwrap());
    let run = Run::with(&server, folder.path(), |setup| setup.is_packaged = false).begin();
    let dial = RelayDialOutcome {
        dial_id: "0123456789abcdef".to_owned(),
        stack: "node",
        outcome: DialResult::Opened,
    };
    run.reporting.add_relay_dial_breadcrumb(&dial);
    // One that says nothing of where it comes from is no step.
    run.sender.add_breadcrumb(Breadcrumb::default());
    run.sender.set_context(
        "host_memory",
        [("freeMb".to_owned(), 512.into())].into_iter().collect(),
    );
    let facts = Facts {
        error: CaughtError {
            name: Some("SpawnError".to_owned()),
            message: format!("no {MARKER}"),
            ..Facts::default().error
        },
        ..Facts::default()
    };
    let error = Caught::new(facts, Some(Caught::named("IoError", MARKER)));
    let group = [("attempts".to_owned(), 3.into())];
    let details = ReportDetails {
        contexts: [("spawn".to_owned(), group.into_iter().collect())]
            .into_iter()
            .collect(),
        fingerprint: Some(vec!["spawn".to_owned(), "EACCES".to_owned()]),
        level: ReportLevel::Warning,
        ..ReportDetails::default()
    };
    assert!(run.reporting.report_handled_error(&error, details));
    let is_sent = run.reporting.report_message(
        "Host memory census at low commit",
        Tags::new(),
        None,
        ReportDetails::default().contexts,
    );
    assert!(is_sent);
    run.settle();
    let all = arrived(&server);
    let (event, message) = (&all[0].0, &all[1].0);
    assert_eq!(event.environment.as_deref(), Some("development"));
    assert_eq!(event.level, Level::Warning);
    assert_eq!(*event.fingerprint, ["spawn", "EACCES"]);
    let fields = |name: &str| match event.contexts.get(name) {
        Some(Context::Other(fields)) => fields.clone(),
        other => panic!("{name}: {other:?}"),
    };
    assert_eq!(fields("spawn")["attempts"], 3);
    assert_eq!(fields("host_memory")["freeMb"], 512);
    assert_eq!(event.breadcrumbs.len(), 1);
    let crumb = event.breadcrumbs.first().unwrap();
    assert_eq!(crumb.level, Level::Info);
    assert_eq!(crumb.data["relay_dial_id"], "0123456789abcdef");
    let classes: Vec<_> = event.exception.iter().map(|error| &*error.ty).collect();
    assert_eq!(classes, ["IoError", "SpawnError"], "the outer one is last");
    assert_eq!(
        event.exception[0].value, None,
        "nobody knows whose words it has"
    );
    assert_eq!(message.level, Level::Info);
    assert_eq!(
        message.message.as_deref(),
        Some("Host memory census at low commit")
    );
    for request in server.requests() {
        assert!(!String::from_utf8_lossy(&request.body).contains(MARKER));
    }
}

/// A build whose page has no number still sends, without what ties the page to its names.
#[test]
fn the_page_of_the_app_that_crashed_says_when() {
    let (server, folder) = (StandIn::start(), tempfile::tempdir().unwrap());
    let run = Run::with(&server, folder.path(), |setup| setup.page = None).begin();
    run.sender.report(Seen::GonePage(GonePage {
        process: "renderer",
        reason: "crashed",
        code: None,
    }));
    run.sender.report(Seen::PageError(Box::new(PageError {
        error: CaughtError {
            name: Some("Error".to_owned()),
            stack: Some(
                "Error\n    at http://127.0.0.1:81/a.wasm:wasm-function[7]:0x1f2".to_owned(),
            ),
            ..Facts::default().error
        },
        how: PageFailure::Uncaught,
        tags: Tags::new(),
        contexts: ReportDetails::default().contexts,
        fingerprint: None,
    })));
    run.settle();
    let all = arrived(&server);
    let gone = &all[0].0;
    assert_eq!(gone.message.as_deref(), Some("'renderer' process crashed"));
    let Some(Context::Other(crash)) = gone.contexts.get("native_crash") else {
        panic!("{:?}", gone.contexts);
    };
    assert!(crash["crash_time"].as_str().unwrap().ends_with('Z'));
    assert!(all[1].0.debug_meta.images.is_empty());
}

#[test]
fn before_its_start_a_sender_takes_nothing_and_it_starts_once() {
    let (server, folder) = (StandIn::start(), tempfile::tempdir().unwrap());
    let run = Run::new(&server, folder.path());
    let message = || Capture {
        what: Captured::Message("Host memory census at low commit".to_owned()),
        level: CaptureLevel::Error,
        tags: Tags::new(),
        contexts: ReportDetails::default().contexts,
        fingerprint: None,
    };
    run.sender.set_user("client-0");
    run.sender.set_context("early", serde_json::Map::new());
    run.sender.add_breadcrumb(Breadcrumb::default());
    assert!(run.sender.capture(message()).is_err());
    run.reporting.init(None, None, None);
    let hello = Capture {
        what: Captured::Message("Hello".to_owned()),
        ..message()
    };
    run.sender.capture(hello).unwrap();
    let run = run.begin();
    run.sender.start(&SDK_OPTIONS).unwrap();
    run.sender.capture(message()).unwrap();
    run.settle();
    let all = arrived(&server);
    let users: Vec<_> = all
        .iter()
        .map(|(event, _)| event.user.as_ref().unwrap().id.as_deref())
        .collect();
    assert_eq!(users, [Some("client-0"), Some("client-1")]);
    let event = &all[1].0;
    assert!(!event.contexts.contains_key("early"));
    assert!(event.breadcrumbs.is_empty());
}

#[test]
fn a_report_goes_out_although_the_disk_takes_none() {
    let (server, folder) = (StandIn::start(), tempfile::tempdir().unwrap());
    let run = Run::new(&server, folder.path());
    // A file stands where the folder of the reports would be.
    fs::write(run.spool.folder(), "no folder").unwrap();
    let run = run.begin();
    run.sender.report(Seen::GonePage(GonePage {
        process: "renderer",
        reason: "crashed",
        code: None,
    }));
    run.settle();
    assert_eq!(arrived(&server).len(), 1);
}

#[test]
fn a_report_the_server_refuses_is_not_sent_again() {
    let (server, folder) = (StandIn::start(), tempfile::tempdir().unwrap());
    Spool::in_data_folder(folder.path())
        .keep(&panic_of_a_worker())
        .unwrap();
    server.answer("400 Bad Request");
    for _ in 0..2 {
        Run::started(&server, folder.path());
    }
    assert_eq!((server.requests().len(), files_in(folder.path())), (1, 0));
}

#[test]
fn nothing_goes_out_when_a_switch_is_off() {
    for (telemetry, reporting) in [(Some("0"), None), (None, Some("0"))] {
        let (server, folder) = (StandIn::start(), tempfile::tempdir().unwrap());
        let run = Run::new(&server, folder.path());
        run.spool.keep(&panic_of_a_worker()).unwrap();
        run.reporting.init(None, telemetry, reporting);
        let error = Caught::named("Error", "spawn failed");
        assert!(
            !run.reporting
                .report_handled_error(&error, ReportDetails::default())
        );
        run.sender.look_at_records();
        run.sender.report(Seen::GonePage(GonePage {
            process: "renderer",
            reason: "crashed",
            code: None,
        }));
        run.sender.end();
        run.settle();
        assert_eq!(server.requests().len(), 0);
    }
}
