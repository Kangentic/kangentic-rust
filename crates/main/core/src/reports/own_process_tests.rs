//! What the whole process reports. There is one such place in a process, so each test here plays itself once more in a
//! program of its own, with the reports on. What it sends goes to a server on this computer.

#[expect(
    dead_code,
    reason = "these tests read what arrives and change no answer"
)]
#[path = "../../../error-sender/tests/stand_in.rs"]
mod stand_in;

use std::env;
use std::path::Path;
use std::process::Command;
use std::rc::Rc;

use kangentic_activity_tracking::{SystemClock, Timers};
use kangentic_agent_common::telemetry::{HandledError, Telemetry as _};
use kangentic_analytics::analytics::handled_report::{self, ReportLevel};
use kangentic_artifacts::artifacts::domain_report::MessageReports as _;
use kangentic_browser_pane::{ProcessFailure, ProcessFailureReason, ProcessKind, UnavailablePanes};
use kangentic_config::databases::SoftlyOptions;
use kangentic_config::outside::{self as settings, HandledReport, ReportTags};
use kangentic_crash_reports::{Kind, Record, Spool};
use kangentic_db_repositories::{FailureLog as _, ProjectRoots as _, SoftAccess};
use kangentic_ipc_task_lifecycle::app::OpenProject as _;
use kangentic_ipc_task_lifecycle::tasks::task_write_announce::SenderPage;
use kangentic_retrieval_index::worker::retrieval_client::RetrievalApp as _;
use kangentic_shared_types::{McpConnectionCheck, SeenByCore};
use kangentic_window_api::messages::{mcp_server, swimlanes, tasks};
use tokio::task::LocalSet;

use super::super::desk::Desk;
use super::super::outside::{FoldersOfReports, Log, SilentTelemetry};
use super::super::retrieval::search::AroundTheWorker;
use super::super::thread::DeskThread;
use super::*;
use stand_in::StandIn;

use super::super::agent::tools::report_start_failure;
use super::super::db::database_dialog::DatabaseDialog;
use super::super::startup::from_app::{FromApp, hand_in};
use super::super::startup::services::TOOL_SERVER;

/// Set in the program that plays one test. It names the data folder.
const PLAYED_IN: &str = "KANGENTIC_TEST_REPORTS_IN";
/// Stands for whatever belongs to the user.
const OF_THE_USER: &str = "zebra-marker";
const IN_TIME: Duration = Duration::from_secs(20);

struct Played {
    server: StandIn,
    spool: Spool,
    reports: Arc<Reports>,
}

/// None in the program that starts the other one, which has passed then.
fn alone(test: &str) -> Option<Played> {
    if let Some(folder) = env::var_os(PLAYED_IN) {
        let guard = RunGuard::new(Path::new(&folder)).unwrap();
        let (server, spool) = (StandIn::start(), Spool::in_data_folder(guard.data_dir()));
        let sender = sender_to(server.address(), spool.clone());
        let reports = Reports::of(sender, &guard, Handle::current());
        return Some(Played {
            server,
            spool,
            reports,
        });
    }
    // A path is of the user too, so the data folder has the marker in its name.
    let folder = tempfile::Builder::new()
        .prefix(OF_THE_USER)
        .tempdir()
        .unwrap();
    let (_, module) = module_path!().split_once("::").unwrap();
    let ended = Command::new(env::current_exe().unwrap())
        .args([&format!("{module}::{test}"), "--exact", "--nocapture"])
        .env(PLAYED_IN, folder.path())
        .env("KANGENTIC_ERROR_REPORTING", "1")
        .env_remove("KANGENTIC_TELEMETRY")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&ended.stdout);
    let errors = String::from_utf8_lossy(&ended.stderr);
    assert!(ended.status.success(), "{said}{errors}");
    assert!(said.contains("1 passed"), "{said}");
    None
}

impl Played {
    /// Each event that arrived.
    fn arrived(&self) -> Vec<Value> {
        self.reports.flush(IN_TIME);
        let requests = self.server.requests().into_iter();
        let events = requests.map(|request| {
            let text = String::from_utf8(request.body).unwrap();
            assert!(!text.contains(OF_THE_USER), "{text}");
            // The head of the envelope, the head of the event, and the event.
            serde_json::from_str(text.lines().nth(2).unwrap()).unwrap()
        });
        events.collect()
    }

    /// What each says in a word: its message or its class, and the part of the app it names.
    fn said(&self) -> Vec<String> {
        let events = self.arrived().into_iter().map(|event| {
            let thrown = event["exception"]["values"].as_array();
            let class = thrown.and_then(|all| all.last()?["type"].as_str());
            let what = class.or(event["message"].as_str()).unwrap();
            let source = event["tags"]["source"].as_str().unwrap_or("none");
            format!("{what} of {source}")
        });
        events.collect()
    }
}

fn tagged(source: &str) -> ReportDetails {
    ReportDetails {
        tags: [("source".to_owned(), source.to_owned())].into(),
        ..ReportDetails::default()
    }
}

fn caught(name: &str) -> Caught {
    Caught::named(name, &format!("no {OF_THE_USER}"))
}

fn ended(program: ProgramName, process_id: u32) -> Record {
    let mut record = Record::new(program, failures::this_build(), Kind::Exit { code: 3 });
    record.process_id = process_id;
    record
}

// runs-here: it starts only this test program again, which ends by itself
#[tokio::test(flavor = "multi_thread")]
async fn what_each_part_of_the_core_catches_arrives_once() {
    let Some(played) = alone("what_each_part_of_the_core_catches_arrives_once") else {
        return;
    };
    let reports = &played.reports;
    assert!(here().is_none());
    reports.publish();
    assert!(reports.may_send());
    let log: &dyn ErrorReports = &Log;

    // One from before the start waits for it. So many wait, and no more.
    assert!(log.report_handled_error(&caught("EarlyError"), tagged("early")));
    for _ in 1..MOST_WAITING {
        assert!(log.report_handled_error(&caught("EarlyError"), tagged("early")));
    }
    assert!(!log.report_handled_error(&caught("EarlyError"), tagged("early")));
    assert!(!Log.is_active());
    assert_eq!(played.server.requests().len(), 0);
    reports.start(None);
    reports.start(None);
    assert!(Log.is_active());
    assert!(claim_site("example.com") && !claim_site("example.com"));

    log.report_handled_error(&caught("LogError"), tagged("log"));
    let mut settings_of_the_user = caught("RefusedError").facts().clone();
    settings_of_the_user.is_user_configuration = true;
    let refused = Caught::new(settings_of_the_user, None);
    assert!(!log.report_handled_error(&refused, tagged("log")));
    let mut of_the_terminals = tagged("pty_host");
    of_the_terminals
        .tags
        .insert("code".to_owned(), "uncaught".to_owned());
    assert!(
        log.report_handled_error(&caught(PANIC), of_the_terminals),
        "its record says so already"
    );

    let error = std::io::Error::other(OF_THE_USER);
    Log.report(&error, "open");
    let access = SoftAccess {
        operation: "listAll",
        note: "The list reads as empty.",
        tag: "[db]",
        expected: false,
    };
    Log.degraded(&error, access);
    let of_settings: &dyn settings::ErrorReports = &Log;
    of_settings.report(
        "config",
        caught("ConfigError").error(),
        ReportTags::default(),
        ReportLevel::Error,
    );
    of_settings.send(HandledReport {
        message: "EACCES: rename failed".to_owned(),
        tags: [("source", "write".to_owned())].into(),
        fingerprint: vec!["write".to_owned()],
    });
    assert!(Log.report_message(
        "Handled artifact message",
        tagged("artifacts").tags,
        vec!["artifacts".to_owned()]
    ));
    let contexts = serde_json::json!({ "spawn": { "attempts": 3 }, "no_group": 3 });
    SilentTelemetry.report_handled_error(HandledError {
        message: "Handled spawn failure".to_owned(),
        tags: [("source".to_owned(), "spawn".to_owned())]
            .into_iter()
            .collect(),
        contexts: contexts.as_object().unwrap().clone(),
        fingerprint: Vec::new(),
    });
    reports.on_table_high()(&Tags::new());

    let said = played.said();
    let expected = [
        "EarlyError of early",
        "LogError of log",
        "Error of db",
        "ConfigError of config",
        "Error of write",
        "Handled artifact message of artifacts",
        "Error of spawn",
        "Main process descriptor table high of none",
    ];
    assert_eq!(said, expected);
    let all = played.arrived();
    let spawn = &all[6]["contexts"];
    assert_eq!(spawn["spawn"]["attempts"], 3);
    assert!(spawn.get("no_group").is_none());
    let tags = &all[1]["tags"];
    assert_eq!(tags["main_window"], "none", "{tags}");
    assert_eq!(tags["app_focused"], "no", "{tags}");
}

// runs-here: it starts only this test program again, which ends by itself
#[tokio::test(flavor = "multi_thread")]
async fn a_database_that_does_not_open_is_one_report_whoever_asked_for_it() {
    let Some(played) = alone("a_database_that_does_not_open_is_one_report_whoever_asked_for_it")
    else {
        return;
    };
    played.reports.publish();
    played.reports.start(None);
    let guard = &played.reports.guard;
    let file = guard.data_dir().join("index.db");
    std::fs::write(file, format!("no database, but {OF_THE_USER}").repeat(200)).unwrap();
    let playing = async {
        let timers = Rc::new(Timers::new(Rc::new(SystemClock::default())));
        let desk = Desk::new(guard, Handle::current(), timers).unwrap();
        let read = |operation| {
            let options = SoftlyOptions {
                notify: true,
                ..SoftlyOptions::default()
            };
            let read = || desk.databases.global().map(drop);
            desk.soft.softly(operation, (), read, options);
        };
        read("projects.list");
        read("projects.list");
        // Once the program has its dialog, it reports what the desk reported before.
        DatabaseDialog::new(&desk, &Arc::default()).tell_of_failures();
        read("projects.getLastOpened");
        // A read that fails while the database is open is a report of its own, and the first is enough.
        for operation in ["groups.list", "projects.list"] {
            let options = SoftlyOptions {
                notify: true,
                ..SoftlyOptions::default()
            };
            let read = || Err::<(), _>(std::io::Error::other(OF_THE_USER));
            desk.soft.softly(operation, (), read, options);
        }
    };
    LocalSet::new().run_until(playing).await;
    let arrived = played.arrived();
    let about = |event: &Value| {
        let tags = ["source", "stage", "operation", "database"];
        tags.map(|tag| event["tags"][tag].as_str().unwrap_or("none").to_owned())
    };
    let about: Vec<_> = arrived.iter().map(about).collect();
    let opening = about.iter().filter(|tags| tags[0] == "db_open").count();
    assert_eq!(opening, 1, "{about:?}");
    let reading: Vec<_> = about
        .iter()
        .filter(|tags| tags[0] == "global_db_read")
        .collect();
    assert_eq!(
        reading,
        [&["global_db_read", "none", "groups.list", "global"].map(str::to_owned)],
        "{about:?}"
    );
}

// runs-here: it starts only this test program again, which ends by itself
#[tokio::test(flavor = "multi_thread")]
async fn a_page_or_a_program_that_is_gone_is_reported_and_one_that_closed_is_not() {
    let test = "a_page_or_a_program_that_is_gone_is_reported_and_one_that_closed_is_not";
    let Some(played) = alone(test) else {
        return;
    };
    played.reports.publish();
    played.reports.start(None);
    let failed = |kind, reason| ProcessFailure {
        kind,
        reason,
        exit_code: Some(5),
    };
    // The pushes that the app itself has, so a desk that hands over no report fails here.
    let guard = &played.reports.guard;
    let making = async {
        let timers = Rc::new(Timers::new(Rc::new(SystemClock::default())));
        let desk = Desk::new(guard, Handle::current(), timers).unwrap();
        desk.pushes.clone()
    };
    let pushes = LocalSet::new().run_until(making).await;
    for failure in [
        failed(ProcessKind::Page, ProcessFailureReason::Crashed),
        failed(ProcessKind::Browser, ProcessFailureReason::Unresponsive),
        failed(ProcessKind::Browser, ProcessFailureReason::Crashed),
    ] {
        pushes.page_failed("artifact-viewer", &failure, OF_THE_USER);
    }
    page_gone("artifact-viewer", "clean-exit", Some(0));
    page_failed(PageFailed {
        error: CaughtError {
            name: Some("DrawError".to_owned()),
            message: "Handled render failure: DrawError".to_owned(),
            ..CaughtError::default()
        },
        tags: tagged("render").tags,
        contexts: HandledErrorContexts::new(),
        fingerprint: None,
    });
    let record = serde_json::json!({
        "ts": "2026-01-01T00:00:00.000Z",
        "kind": "renderer-window-error",
        "source": "renderer",
        "message": OF_THE_USER,
        "stack": null,
        "origin": null,
        "context": null,
        "versions": { "kangentic": "", "electron": "", "node": "", "chrome": "" },
    });
    let mut record: CrashRecord = serde_json::from_value(record).unwrap();
    page_reported(&record, Some("monitor".to_owned()), true);
    page_reported(&record, Some("stats".to_owned()), false);
    record.message = "Uncaught Error: write EPIPE".to_owned();
    page_reported(&record, None, false);

    // The end of a worker is a reason to look at once at what it wrote down.
    played.reports.flush(IN_TIME);
    let worker = ended(ProgramName::SearchWorker, 7);
    played.spool.keep(&worker).unwrap();
    worker_ended("a thread of the core", 0xc000_0005);
    worker_ended("kangentic-pty-host", 0);
    worker_ended("kangentic-embeddings", 0);
    worker_ended("kangentic-dictation", 0);
    played.reports.flush(IN_TIME);
    assert!(played.spool.has_any(), "nobody has looked yet");
    let crash = if cfg!(windows) { 0xc000_0005 } else { 139 };
    SilentTelemetry.worker_ended("kangentic-retrieval", None);
    played.reports.flush(IN_TIME);
    assert!(played.spool.has_any(), "nobody knows how it ended");
    SilentTelemetry.worker_ended("kangentic-retrieval", Some(crash));

    let said = played.said();
    let expected = [
        "An artifact viewer page crashed of none",
        "DrawError of render",
        "Error of none",
        "The program search-worker ended with code 3 of none",
    ];
    assert_eq!(said, expected);
    assert!(!played.spool.has_any());
    assert_eq!(played.arrived()[2]["tags"]["window_kind"], "stats");
}

// runs-here: it starts only this test program again, which ends by itself
#[tokio::test(flavor = "multi_thread")]
async fn each_way_to_lose_a_page_is_named_and_an_end_from_outside_is_none() {
    let test = "each_way_to_lose_a_page_is_named_and_an_end_from_outside_is_none";
    let Some(played) = alone(test) else {
        return;
    };
    played.reports.publish();
    played.reports.start(None);
    let lost = [
        "crashed",
        "oom",
        "abnormal-exit",
        "launch-failed",
        "integrity-failure",
    ];
    for reason in lost.into_iter().chain(["killed", "clean-exit", "evicted"]) {
        page_gone("renderer", reason, Some(5));
    }
    let arrived = played.arrived();
    let reasons = arrived.iter().map(|event| &event["tags"]["exit.reason"]);
    assert_eq!(reasons.collect::<Vec<_>>(), lost);
}

// runs-here: it starts only this test program again, which ends by itself
#[tokio::test(flavor = "multi_thread")]
async fn a_worker_that_ended_with_any_error_has_its_records_read() {
    let test = "a_worker_that_ended_with_any_error_has_its_records_read";
    let Some(played) = alone(test) else {
        return;
    };
    played.reports.publish();
    played.reports.start(None);
    for (service, program) in [
        ("kangentic-pty-host", ProgramName::Terminals),
        ("kangentic-embeddings", ProgramName::EmbedWorker),
        ("kangentic-dictation", ProgramName::DictationWorker),
    ] {
        played.reports.flush(IN_TIME);
        played.spool.keep(&ended(program, 7)).unwrap();
        // The code of a program that panicked.
        worker_ended(service, 101);
        played.reports.flush(IN_TIME);
        assert!(!played.spool.has_any(), "{service}");
    }
    assert_eq!(played.said().len(), 3);
}

// runs-here: it starts only this test program again, which ends by itself
#[tokio::test(flavor = "multi_thread")]
async fn what_happened_before_the_start_keeps_its_time_and_its_user() {
    let test = "what_happened_before_the_start_keeps_its_time_and_its_user";
    let Some(played) = alone(test) else {
        return;
    };
    let reports = &played.reports;
    reports.publish();
    page_gone("renderer", "crashed", Some(5));
    assert!(reports.handled(&caught("EarlyError"), tagged("early")));
    played.spool.keep(&ended(ProgramName::Core, 7)).unwrap();
    let file = reports.guard.data_dir().join(CLIENT_ID_FILE);
    std::fs::write(file, r#"{"clientId":"client-1"}"#).unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let started = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let started = started.unwrap().as_secs_f64();
    reports.start(None);
    let all = played.arrived();
    assert_eq!(all.len(), 3);
    for event in &all {
        assert_eq!(event["user"]["id"], "client-1");
        assert!(event["timestamp"].as_f64().unwrap() < started, "{event}");
    }
    reports.set_user("client-2");
    reports.handled(&caught("LaterError"), tagged("later"));
    assert_eq!(played.arrived()[3]["user"]["id"], "client-2");
}

// runs-here: it starts only this test program again, which ends by itself
#[tokio::test(flavor = "multi_thread")]
async fn every_part_of_the_core_sees_one_state_of_the_run() {
    let Some(played) = alone("every_part_of_the_core_sees_one_state_of_the_run") else {
        return;
    };
    let reports = &played.reports;
    assert!(run_state_tags().is_empty());
    assert_eq!(redacted("as it was"), "as it was");
    assert!(!Arc::ptr_eq(&run_state(), &run_state()));
    assert!(!Arc::ptr_eq(&descriptors(), &descriptors()));
    reports.publish();
    assert!(Arc::ptr_eq(&run_state(), &reports.run_state));
    assert!(Arc::ptr_eq(&descriptors(), &reports.descriptors));
    note_app_nap_failure();
    let tags = run_state_tags();
    assert_eq!(tags["cpu_speed_limit"], "unknown");
    assert!(tags.contains_key("since_wake"), "{tags:?}");

    let root = env::temp_dir().join(OF_THE_USER);
    let root = root.to_string_lossy();
    FoldersOfReports.remember(&[&root]);
    let printed = format!("thread 'x' panicked at a.rs:1:2:\nno title\nnote: run with {root}");
    let sent = SilentTelemetry.redact_event_text(&printed);
    assert!(sent.starts_with("thread 'x' panicked at a.rs:1:2\nnote: run with "));
    assert!(!sent.contains(OF_THE_USER), "{sent}");

    let around = &reports.around;
    assert!(!handled_report::ErrorReports::is_shutting_down(
        &*reports.handled
    ));
    let quitting = Arc::new(ShutdownFlag::default());
    around.quitting.set(Arc::clone(&quitting)).ok().unwrap();
    quitting.set();
    assert!(handled_report::ErrorReports::is_shutting_down(
        &*reports.handled
    ));
    assert!(ShutdownState::is_shutting_down(&**around));
}

/// The database refuses every new task, with a text of the user.
fn refuse_new_tasks(desk: &Desk) -> super::super::desk::Result<()> {
    let project = desk.open_now.id().unwrap();
    let refuses = format!(
        "CREATE TRIGGER refuses BEFORE INSERT ON tasks BEGIN SELECT RAISE(ABORT, '{OF_THE_USER}'); END"
    );
    let database = desk.databases.project(&project)?;
    database.execute_batch(&refuses).unwrap();
    Ok(())
}

// runs-here: it starts only this test program again, which ends by itself, and its server listens on 127.0.0.1 alone
#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_fails_in_a_whole_core_arrives_once_and_a_wrong_address_never() {
    let test = "a_message_that_fails_in_a_whole_core_arrives_once_and_a_wrong_address_never";
    let Some(played) = alone(test) else {
        return;
    };
    played.reports.publish();
    played.reports.start(None);
    let folder = tempfile::tempdir().unwrap();
    let guard = RunGuard::new(folder.path()).unwrap();
    // An address that no computer has, because it is kept for examples.
    let settings = serde_json::json!({ "mcpServer": { "bindAddress": "192.0.2.1" } });
    let file = guard.data_dir().join("config.json");
    std::fs::write(file, settings.to_string()).unwrap();
    let desk = DeskThread::start(&guard, Handle::current()).unwrap();
    let page = || SenderPage {
        id: 1,
        is_destroyed: false,
    };
    let columns = desk.answer(page(), swimlanes::List { project_id: None });
    let column = columns.await.unwrap().remove(0).id;
    desk.ask(refuse_new_tasks).await.unwrap();
    for _ in 0..2 {
        let input = serde_json::json!({ "title": "one", "description": "", "swimlane_id": column });
        let asked = serde_json::json!({ "input": input, "projectId": null });
        let asked: tasks::Create = serde_json::from_value(asked).unwrap();
        let failure = desk.answer(page(), asked).await.unwrap_err();
        assert!(failure.message.contains(OF_THE_USER), "{failure:?}");
        assert_eq!(failure.seen, SeenByCore::Reported);
    }
    desk.start_service(TOOL_SERVER);
    let sources = || {
        let arrived = played.arrived().into_iter();
        let sources = arrived.map(|event| event["tags"]["source"].as_str().unwrap().to_owned());
        sources.collect::<Vec<_>>()
    };
    // It waits for the start, which fails.
    let checked = desk.answer(page(), mcp_server::CheckConnection { options: None });
    let checked = checked.await.unwrap();
    assert!(
        !matches!(checked, McpConnectionCheck::Connected { .. }),
        "{checked:?}"
    );
    // One that is no setting of the user.
    let refused = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
    report_start_failure(Log, &refused);
    let both = async {
        while sources().len() < 2 {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    let both = tokio::time::timeout(IN_TIME, both).await;
    assert!(both.is_ok(), "{:?}", sources());
    desk.finish().await;
    assert_eq!(sources(), ["ipc_handler", "mcp_server_start"]);
    let server_failure = &played.arrived()[1];
    assert_eq!(
        server_failure["tags"]["errno"], "EACCES",
        "{server_failure}"
    );
}

// runs-here: it starts only this test program again, which ends by itself
#[tokio::test(flavor = "multi_thread")]
async fn a_core_that_may_not_send_says_that_nothing_was_reported() {
    let Some(played) = alone("a_core_that_may_not_send_says_that_nothing_was_reported") else {
        return;
    };
    let failure = || HandledError {
        message: "Handled spawn failure".to_owned(),
        tags: [("source".to_owned(), "spawn".to_owned())]
            .into_iter()
            .collect(),
        contexts: serde_json::Map::new(),
        fingerprint: Vec::new(),
    };
    let log: &dyn ErrorReports = &Log;
    // Before anybody has made the reports, and then with ones that have no server.
    assert!(!log.report_handled_error(&caught("LogError"), tagged("log")));
    SilentTelemetry.report_handled_error(failure());
    let folder = tempfile::tempdir().unwrap();
    let guard = RunGuard::new(folder.path()).unwrap();
    let silent = Reports::of(None, &guard, Handle::current());
    silent.publish();
    silent.start(None);
    assert!(!log.report_handled_error(&caught("LogError"), tagged("log")));
    SilentTelemetry.report_handled_error(failure());
    page_gone("renderer", "crashed", None);
    assert!(!claim_site("example.com"));
    assert!(!guard.data_dir().join(TOLD_SITES_FILE).exists());
    assert!(!Log.is_active());
    silent.flush(IN_TIME);
    assert!(played.arrived().is_empty());
    assert!(!Spool::in_data_folder(guard.data_dir()).has_any());
}

// runs-here: it starts only this test program again, which ends by itself
#[tokio::test(start_paused = true)]
async fn a_busy_database_and_too_many_files_say_who_held_them() {
    let Some(played) = alone("a_busy_database_and_too_many_files_say_who_held_them") else {
        return;
    };
    let reports = &played.reports;
    reports.publish();
    reports.start(None);
    let search = AroundTheWorker(WindowLink::new(Arc::new(UnavailablePanes)).0);
    let failed = |class: &str, errno: &str| {
        let mut details = tagged("db");
        details.tags.insert("errno".to_owned(), errno.to_owned());
        reports.handled(&caught(class), details);
    };
    failed("FullError", "EMFILE");
    // Two of one class would be one report and a count.
    for (class, gap) in [
        ("HeldError", SchedulingGap::Yes),
        ("FreeError", SchedulingGap::No),
        ("OldError", SchedulingGap::Unknown),
    ] {
        reports.follow_terminals(move |_| gap);
        failed(class, "SQLITE_BUSY");
        // It waits a moment for whoever holds the database. The clock of this test does not.
        tokio::time::sleep(Duration::from_millis(SQLITE_BUSY_REPORT_DELAY_MS * 2)).await;
        // From the second report on, the search is one that held it.
        search.record_write_hold(7_000.0);
    }
    let all = played.arrived();
    let held: Vec<_> = all
        .iter()
        .filter(|event| event["tags"]["errno"] == "SQLITE_BUSY")
        .map(|event| {
            let busy = &event["contexts"]["sqlite_busy"];
            ["pty_host_held", "retrieval_longest_hold"].map(|who| busy[who].as_str().unwrap())
        })
        .collect();
    let expected = [["yes", "none"], ["no", "5-10s"], ["unknown", "5-10s"]];
    assert_eq!(held, expected);
    let files = all.iter().find(|event| event["tags"]["errno"] == "EMFILE");
    assert!(files.unwrap()["contexts"]["descriptor_table"].is_object());
}

// runs-here: it starts only this test program again, which ends by itself
#[tokio::test(flavor = "multi_thread")]
async fn a_core_that_failed_once_starts_at_once_and_its_report_goes_out_beside_it() {
    let test = "a_core_that_failed_once_starts_at_once_and_its_report_goes_out_beside_it";
    let Some(played) = alone(test) else {
        return;
    };
    let reports = &played.reports;
    reports.send_earlier_failures().await;
    assert!(!reports.reporting.is_active(), "there is nothing to send");
    played.spool.keep(&ended(ProgramName::Core, 7)).unwrap();
    reports.send_earlier_failures().await;
    let since = std::time::Instant::now();
    while played.server.requests().is_empty() {
        assert!(since.elapsed() < IN_TIME, "nothing arrived");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        played.said(),
        ["The program core ended with code 3 of none"]
    );
}

// runs-here: it starts only this test program again, which ends by itself
#[tokio::test(flavor = "multi_thread")]
async fn a_core_that_keeps_failing_sends_its_reports_before_it_goes_on() {
    let Some(played) = alone("a_core_that_keeps_failing_sends_its_reports_before_it_goes_on")
    else {
        return;
    };
    for process_id in [7, 8] {
        let record = ended(ProgramName::Core, process_id);
        played.spool.keep(&record).unwrap();
    }
    played.reports.send_earlier_failures().await;
    assert!(
        !played.server.requests().is_empty(),
        "it has waited for them"
    );
}

// runs-here: it starts only this test program again, which ends by itself
#[tokio::test(flavor = "multi_thread")]
async fn a_core_that_ends_early_still_sends_what_it_caught() {
    let Some(played) = alone("a_core_that_ends_early_still_sends_what_it_caught") else {
        return;
    };
    let reports = &played.reports;
    assert!(reports.handled(&caught("StartError"), tagged("start")));
    reports.end();
    assert_eq!(played.said(), ["StartError of start"]);
}

// runs-here: it starts only this test program again, which ends by itself
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_says_nothing_does_not_hold_up_the_end() {
    if env::var_os(PLAYED_IN).is_none() {
        alone("a_server_that_says_nothing_does_not_hold_up_the_end");
        return;
    }
    let folder = env::var_os(PLAYED_IN).unwrap();
    let guard = RunGuard::new(Path::new(&folder)).unwrap();
    // The system takes the connection, and nobody reads from it.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = silent.local_addr().unwrap().port();
    let address = format!("http://0123456789abcdef@127.0.0.1:{port}/42");
    let sender = sender_to(address, Spool::in_data_folder(guard.data_dir()));
    let reports = Reports::of(sender, &guard, Handle::current());
    assert!(reports.handled(&caught("StartError"), tagged("start")));
    let since = std::time::Instant::now();
    reports.end();
    assert!(since.elapsed() < LAST_ONES * 5);
    drop(silent);
    // The next start brings it to a server that answers.
    let server = StandIn::start();
    let sender = sender_to(server.address(), Spool::in_data_folder(guard.data_dir()));
    let next = Reports::of(sender, &guard, Handle::current());
    next.start(None);
    next.flush(IN_TIME);
    assert_eq!(server.requests().len(), 1);
}

// runs-here: it starts only this test program again, which ends by itself
#[tokio::test(flavor = "multi_thread")]
async fn a_report_has_the_number_of_the_page_that_the_app_handed_in() {
    const NUMBER: &str = "0123456789abcdef0123456789abcdef";

    if env::var_os(PLAYED_IN).is_some() {
        hand_in(FromApp {
            page_number: Some(NUMBER),
            ..FromApp::default()
        });
    }
    let Some(played) = alone("a_report_has_the_number_of_the_page_that_the_app_handed_in") else {
        return;
    };
    played.reports.publish();
    played.reports.start(None);
    page_failed(PageFailed {
        error: CaughtError {
            name: Some("DrawError".to_owned()),
            message: "Handled render failure: DrawError".to_owned(),
            stack: Some(
                "DrawError
    at go (http://127.0.0.1/app.wasm:wasm-function[12]:0x1f)"
                    .to_owned(),
            ),
            ..CaughtError::default()
        },
        tags: tagged("render").tags,
        contexts: HandledErrorContexts::new(),
        fingerprint: None,
    });
    let arrived = played.arrived();
    let page = &arrived[0]["debug_meta"]["images"][0];
    assert_eq!(
        page["debug_id"].as_str().unwrap().replace('-', ""),
        NUMBER,
        "{arrived:?}"
    );
}

#[test]
fn a_window_that_is_minimized_is_not_visible() {
    use kangentic_window_link::Standing;

    for minimized in [false, true] {
        let reading = reading_of(Standing {
            minimized,
            ..Standing::default()
        });
        assert_eq!(
            (
                reading.is_minimized,
                reading.is_visible,
                reading.is_destroyed
            ),
            (minimized, !minimized, false)
        );
    }
}

#[tokio::test]
async fn an_address_that_is_none_reports_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let guard = RunGuard::new(folder.path()).unwrap();
    let spool = Spool::in_data_folder(guard.data_dir());
    assert!(sender_to("no address".to_owned(), spool).is_none());
}
