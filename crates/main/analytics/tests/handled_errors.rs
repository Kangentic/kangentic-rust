//! Which caught errors are reported, and with what. What an error is read as and which are reported twice
//! are compared with recordings. The original hands a report to an SDK the recorder refuses, so what goes
//! into a report is checked with the cases of its own tests.

use crate::common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use common::{FakeClock, START, cases, path_patterns, tags};
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_analytics::analytics::error_reporting::{
    SENTRY_STACK_FRAME_LIMIT, resolve_error_reporting_enabled,
};
use kangentic_analytics::analytics::event::ErrorEvent;
use kangentic_analytics::analytics::handled_report::{
    CHROMIUM_NETWORK_CODES, ChokepointDetails, ChokepointReporter, DEFAULT_CHOKEPOINT_KEY_CAP,
    EXPECTED_FAILURE_NAMES, ErrorReports, NETWORK_ERRNOS, ReportDetails, ReportLevel,
    az_server_code_of, cause_tags_of, fingerprint_of, first_frame_of, git_binary_of, git_cause_of,
    git_os_reason_of, git_stderr_kind_of, git_subcommand_of, is_defect_or_environment_failure,
    is_environment_failure, is_expected_failure, is_network_failure, paste_facts_of,
    process_exit_tags_of, ran_for_bucket, send_handled_failure,
};
use kangentic_analytics::analytics::ipc_handler_report::{
    IPC_HANDLER_KEY_CAP, IPC_HANDLER_REPORT_SOURCE, IpcHandlerReports, rejection_to_rethrow,
};
use kangentic_analytics::analytics::redact::{PathRedaction, UserFolders};
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_analytics::outside::Clock;
use kangentic_error_reporting::handled_error_copy::is_runtime_defect;
use kangentic_error_reporting::reported_failure_marker::REPORTED_FAILURE_MARKER;
use kangentic_port_fixtures::Case;
use serde_json::{Value, json};

/// Stands in for the reporting itself.
#[derive(Default)]
struct FakeReports {
    kept: Mutex<Vec<(Caught, ReportDetails)>>,
    /// Happens while a report is on its way.
    during_send: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    sends: AtomicBool,
    quits: AtomicBool,
}

impl FakeReports {
    fn new(sends: bool) -> Arc<Self> {
        let reports = Self::default();
        reports.sends.store(sends, Ordering::SeqCst);
        Arc::new(reports)
    }

    fn count(&self) -> usize {
        self.kept.lock().unwrap().len()
    }

    fn details(&self, index: usize) -> ReportDetails {
        self.kept.lock().unwrap()[index].1.clone()
    }

    fn tags(&self, index: usize) -> Tags {
        self.details(index).tags
    }

    /// Everything that left, to look for what must not.
    fn text(&self) -> String {
        format!("{:?}", self.kept.lock().unwrap())
    }
}

impl ErrorReports for FakeReports {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        self.kept.lock().unwrap().push((error.clone(), details));
        let meanwhile = self.during_send.lock().unwrap().take();
        if let Some(meanwhile) = meanwhile {
            meanwhile();
        }
        self.sends.load(Ordering::SeqCst)
    }

    fn is_shutting_down(&self) -> bool {
        self.quits.load(Ordering::SeqCst)
    }
}

fn reporter(source: &'static str, reports: &Arc<FakeReports>) -> ChokepointReporter {
    ChokepointReporter::new(source, Arc::clone(reports) as Arc<dyn ErrorReports>)
}

/// An error a recording holds, with what it wraps.
fn caught(recorded: &Value) -> Caught {
    let cause = recorded.get("cause").map(caught);
    Caught::new(serde_json::from_value(recorded.clone()).unwrap(), cause)
}

/// An error with a message no report may have in it.
fn error(facts: &Value) -> Caught {
    let mut recorded = json!({ "name": "Error", "message": "failed on Fix Acme billing" });
    let facts = facts.as_object().unwrap().clone();
    recorded.as_object_mut().unwrap().extend(facts);
    caught(&recorded)
}

fn wrapping(cause: &Value) -> Caught {
    let mut cause = cause.clone();
    let members = cause.as_object_mut().unwrap();
    members.entry("name").or_insert(json!("Error"));
    members.entry("message").or_insert(json!("inner"));
    error(&json!({ "cause": cause }))
}

fn defect(message: &str) -> Caught {
    Caught::named("TypeError", message)
}

fn send(reports: &Arc<FakeReports>, error: &Caught) -> bool {
    send_handled_failure(&**reports, "task_move", error, ReportDetails::default())
}

#[test]
fn constants() {
    cases("error-report-constants")[0].assert_returns(&json!({
        "frames": SENTRY_STACK_FRAME_LIMIT,
        "sqliteDelay": common::SQLITE_BUSY_REPORT_DELAY_MS,
        "caps": [DEFAULT_CHOKEPOINT_KEY_CAP, IPC_HANDLER_KEY_CAP],
        "source": IPC_HANDLER_REPORT_SOURCE,
        "expected": EXPECTED_FAILURE_NAMES.as_slice(),
        "errnos": NETWORK_ERRNOS,
        "chromium": CHROMIUM_NETWORK_CODES.as_slice(),
    }));
    for case in cases("resolve-error-reporting-enabled") {
        let (telemetry, reporting) = (
            case.argument::<Option<String>>(0),
            case.argument::<Option<String>>(1),
        );
        case.assert_returns(&resolve_error_reporting_enabled(
            telemetry.as_deref(),
            reporting.as_deref(),
            case.argument(2),
        ));
    }
    for case in cases("ran-for-bucket") {
        #[expect(clippy::cast_possible_truncation, reason = "recorded times are whole")]
        let elapsed = case.argument::<f64>(0) as i64;
        case.assert_returns(&ran_for_bucket(elapsed));
    }
}

#[test]
fn what_an_error_is_read_as() {
    for case in cases("caught-error-facts") {
        let error = caught(&case.argument(0));
        case.assert_returns(&json!({
            "expected": is_expected_failure(&error, false),
            "network": is_network_failure(&error),
            "environment": is_environment_failure(&error),
            "defect": is_defect_or_environment_failure(&error),
            "words": [
                git_cause_of(&error),
                git_os_reason_of(&error),
                git_subcommand_of(&error),
                git_binary_of(&error),
                az_server_code_of(&error),
            ],
            "exit": process_exit_tags_of(&error),
            "cause": cause_tags_of(&error),
            "paste": paste_facts_of(&error),
            "fingerprints": [
                fingerprint_of(&error, ReportLevel::Error),
                fingerprint_of(&error, ReportLevel::Warning),
            ],
            "frame": first_frame_of(&error),
        }));
        assert!(
            is_expected_failure(&error, true),
            "everything is expected while quitting"
        );
    }
}

/// Of what git wrote only the kind is told. A git that waits for the license of Xcode is the user's to mend.
#[test]
fn what_git_wrote_is_told_as_a_kind() {
    for case in cases("newer/git-failure-facts") {
        let error = caught(&case.argument(0));
        case.assert_returns(&json!({
            "expected": is_expected_failure(&error, false),
            "cause": git_cause_of(&error),
            "stderr": git_stderr_kind_of(&error),
        }));
    }
    // It describes one occurrence, so the same failure with another kind is no second one.
    let reports = FakeReports::new(true);
    let reporter = reporter("git_stats", &reports);
    let told = ["fatal_line", "empty"].map(|kind| {
        let failed = error(&json!({ "gitCause": "other", "stderrKind": kind }));
        reporter.report(&failed, ChokepointDetails::default())
    });
    assert_eq!(told, [true, false]);
}

fn details(recorded: &Value) -> ChokepointDetails {
    let read = |name: &str| recorded.get(name).cloned();
    let tags = |name: &str| {
        read(name).map_or_else(Tags::new, |tags| serde_json::from_value(tags).unwrap())
    };
    let level = read("level").map(|level| ReportLevel::from_text(level.as_str().unwrap()).unwrap());
    ChokepointDetails {
        tags: tags("tags"),
        detail_tags: tags("detailTags"),
        correlation_tags: tags("correlationTags"),
        contexts: read("contexts")
            .map(|contexts| serde_json::from_value(contexts).unwrap())
            .unwrap_or_default(),
        fingerprint: read("fingerprint").map(|words| serde_json::from_value(words).unwrap()),
        level: level.unwrap_or_default(),
    }
}

#[test]
fn each_failure_is_reported_once() {
    for case in cases("chokepoint-reporter") {
        let errors: Vec<Caught> = case.argument::<Vec<Value>>(0).iter().map(caught).collect();
        let reports = FakeReports::new(false);
        let mut reporter = reporter("ipc", &reports);
        if let Some(cap) = case.argument::<Option<usize>>(1) {
            reporter = reporter.with_cap(cap);
        }
        let steps: Vec<(i64, Value)> = case.argument(2);
        let answers: Vec<Value> = steps
            .iter()
            .map(|(index, options)| {
                let Ok(index) = usize::try_from(*index) else {
                    reporter.reset();
                    return Value::Null;
                };
                let (error, details) = (&errors[index], details(options));
                if options["fingerprint"][0] == "mark" {
                    error.mark_reported();
                    return Value::Null;
                }
                json!([reporter.report(error, details), error.is_reported()])
            })
            .collect();
        case.assert_returns(&answers);
    }
}

fn user_folders(case: &Case) -> UserFolders {
    UserFolders {
        home_directory: case.argument(1),
        case_insensitive: case.argument(2),
        project_roots: case.argument(3),
    }
}

#[test]
fn folders_are_taken_out() {
    for case in cases("redact-event-text") {
        let redaction = PathRedaction::new(&user_folders(&case), &path_patterns);
        case.assert_returns(&redaction.text(&case.argument::<String>(0)));
    }
    for case in cases("redact-event-paths") {
        let mut event: ErrorEvent = case.argument(0);
        PathRedaction::new(&user_folders(&case), &path_patterns).event(&mut event);
        case.assert_returns(&event);
    }
}

#[test]
fn a_report_has_fixed_words_and_no_message() {
    let reports = FakeReports::new(true);
    let full = error(&json!({ "code": "ENOSPC", "syscall": "open" }));
    let details = ReportDetails {
        tags: tags([("stage", "worktree")]),
        ..ReportDetails::default()
    };
    assert!(send_handled_failure(&*reports, "task_move", &full, details));
    let (sent, details) = reports.kept.lock().unwrap()[0].clone();
    assert_eq!(sent.error().message, "Handled task_move failure: Error");
    let expected = tags([
        ("stage", "worktree"),
        ("source", "task_move"),
        ("error_name", "Error"),
        ("errno", "ENOSPC"),
        ("syscall", "open"),
    ]);
    assert_eq!(details.tags, expected);
    assert!(details.contexts.is_empty());
    assert_eq!(
        details.fingerprint.unwrap(),
        ["handled-env", "Error", "ENOSPC"]
    );
    assert!(full.is_reported());
    assert!(!sent.is_reported(), "the copy is another error");

    let unnamed = json!({ "code": "Unknown system error -102", "errno": -102, "syscall": "open" });
    for (error, tag, value) in [
        (error(&unnamed), "errno", Some("-102")),
        (wrapping(&unnamed), "cause_errno", Some("-102")),
        (
            error(&json!({ "code": "EMFILE", "errno": -4066 })),
            "errno",
            Some("EMFILE"),
        ),
        (error(&json!({ "errno": 1.5 })), "errno", None),
        (
            wrapping(&json!({ "code": "ENOSPC" })),
            "cause_name",
            Some("Error"),
        ),
        (
            wrapping(&json!({ "name": null })),
            "cause_name",
            Some("NonError"),
        ),
        (defect("Fix Acme billing"), "cause_name", None),
        (
            error(&json!({ "gitCause": "missing_object" })),
            "git_cause",
            Some("missing_object"),
        ),
        (
            wrapping(&json!({ "gitCause": "other", "osReason": "busy" })),
            "git_os_reason",
            Some("busy"),
        ),
        (
            wrapping(&json!({ "gitCause": "other", "stderrKind": "fatal_line" })),
            "git_stderr",
            Some("fatal_line"),
        ),
        (error(&json!({ "stderrKind": "Acme" })), "git_stderr", None),
        (
            error(&json!({ "gitSubcommand": "status Acme" })),
            "git_subcommand",
            None,
        ),
        (
            wrapping(&json!({ "gitSubcommand": "merge-base" })),
            "git_subcommand",
            Some("merge-base"),
        ),
        (
            wrapping(&json!({ "gitBinary": "script_shim" })),
            "git_binary",
            Some("script_shim"),
        ),
        (error(&json!({ "gitBinary": "Acme" })), "git_binary", None),
        (
            error(&json!({ "azServerCode": "TF51005: Acme" })),
            "az_server_code",
            None,
        ),
        (
            wrapping(&json!({ "azServerCode": "TF51005" })),
            "az_server_code",
            Some("TF51005"),
        ),
        (
            error(&json!({ "exitCode": 128, "timedOut": false })),
            "timed_out",
            Some("false"),
        ),
        (
            error(&json!({ "code": 2, "killed": false })),
            "exit_code",
            Some("2"),
        ),
        (
            error(&json!({ "signal": "Fix Acme billing" })),
            "exit_signal",
            None,
        ),
        (
            error(&json!({ "code": "ENOSPC", "syscall": "spawn C:\\Acme\\git.exe" })),
            "syscall",
            None,
        ),
        (
            error(&json!({ "name": "PasteSubmitError", "code": "held" })),
            "paste_code",
            Some("held"),
        ),
    ] {
        send(&reports, &error);
        let sent = reports.tags(reports.count() - 1);
        assert_eq!(
            sent.get(tag).map(String::as_str),
            value,
            "{tag} of {error:?}"
        );
    }
    assert!(!reports.text().contains("Acme"));
}

#[test]
fn a_callers_tag_wins_over_one_read_off_the_error_only() {
    let reports = FakeReports::new(true);
    let failed = error(&json!({ "exitCode": 1, "timedOut": true }));
    let own = [
        ("timed_out", "false"),
        ("source", "spoofed"),
        ("error_name", "Spoofed"),
    ];
    let details = ReportDetails {
        tags: tags(own),
        ..ReportDetails::default()
    };
    send_handled_failure(&*reports, "worktree_removal", &failed, details);
    let sent = reports.tags(0);
    assert_eq!(sent["exit_code"], "1");
    assert_eq!(sent["timed_out"], "false");
    assert_eq!(sent["source"], "worktree_removal");
    assert_eq!(sent["error_name"], "Error");

    let details = ChokepointDetails {
        tags: tags([("verb", "read-board")]),
        detail_tags: tags([("ran_for", "<1s"), ("verb", "detail")]),
        correlation_tags: tags([
            ("verb", "other"),
            ("relay_dial_id", "0123456789abcdef"),
            ("source", "x"),
        ]),
        contexts: serde_json::from_value(json!({ "handler": { "attempt": 2 } })).unwrap(),
        ..ChokepointDetails::default()
    };
    assert!(reporter("mobile_verb", &reports).report(&defect("handler failed"), details));
    let sent = reports.tags(1);
    assert_eq!(sent["verb"], "read-board");
    assert_eq!(sent["ran_for"], "<1s");
    assert_eq!(sent["relay_dial_id"], "0123456789abcdef");
    assert_eq!(sent["source"], "mobile_verb");
    assert_eq!(reports.details(1).contexts["handler"]["attempt"], 2);
}

#[test]
fn levels_and_fingerprints() {
    let reports = FakeReports::new(true);
    let missing = || error(&json!({ "code": "ENOENT" }));
    let warning = |fingerprint: Option<Vec<String>>| ChokepointDetails {
        level: ReportLevel::Warning,
        fingerprint,
        ..ChokepointDetails::default()
    };
    let own = Some(vec!["agent-accounts".to_owned(), "probe".to_owned()]);
    reporter("a", &reports).report(&missing(), ChokepointDetails::default());
    reporter("b", &reports).report(&missing(), warning(None));
    reporter("c", &reports).report(&missing(), warning(own));
    reporter("d", &reports).report(&defect("shown"), ChokepointDetails::default());
    reporter("e", &reports).report(&defect("background"), warning(None));
    let sent: Vec<Value> = (0..5)
        .map(|index| {
            let details = reports.details(index);
            json!([details.level, details.fingerprint])
        })
        .collect();
    let expected = [
        json!(["error", ["handled-env", "Error", "ENOENT"]]),
        json!(["warning", ["handled-env", "Error", "ENOENT", "warning"]]),
        json!(["warning", ["agent-accounts", "probe"]]),
        json!(["error", null]),
        json!(["warning", ["{{ default }}", "warning"]]),
    ];
    assert_eq!(sent, expected);
}

#[test]
fn errors_that_were_sent_say_so() {
    let (on, off) = (FakeReports::new(true), FakeReports::new(false));
    let (sent, skipped) = (defect("sent"), defect("reporting off"));
    assert!(send(&on, &sent) && sent.was_sent());
    assert!(!send(&off, &skipped) && skipped.is_reported() && !skipped.was_sent());
    let wrapper = Caught::new(Facts::default(), Some(sent));
    assert!(wrapper.was_sent());

    for (reports, was_sent) in [(&on, true), (&off, false)] {
        let reporter = reporter("ipc", reports);
        let (first, repeat) = (defect("same place"), defect("same place"));
        assert!(reporter.report(&first, ChokepointDetails::default()));
        assert!(!reporter.report(&repeat, ChokepointDetails::default()));
        assert_eq!(repeat.was_sent(), was_sent);
    }

    let reporter = reporter("ipc", &on).with_cap(1);
    let expected = Caught::named("AbortError", "aborted");
    let past_the_cap = Caught::named("RangeError", "second key");
    assert!(!reporter.report(&expected, ChokepointDetails::default()));
    assert!(reporter.report(&defect("first key"), ChokepointDetails::default()));
    assert!(!reporter.report(&past_the_cap, ChokepointDetails::default()));
    assert!(!expected.was_sent() && !past_the_cap.was_sent() && !past_the_cap.is_reported());
}

/// In the original a report is sent within one step, so a repeat always finds the answer.
#[test]
fn a_repeat_that_comes_while_the_first_is_sent_waits_for_the_answer() {
    let reports = FakeReports::new(true);
    let reporter = Arc::new(reporter("ipc", &reports));
    let (nested, repeat) = (defect("same place"), defect("same place"));
    let (tell, told) = std::sync::mpsc::channel();
    let (own, others) = (
        (Arc::clone(&reporter), nested.clone()),
        (Arc::clone(&reporter), repeat.clone()),
    );
    *reports.during_send.lock().unwrap() = Some(Box::new(move || {
        // From inside the send, where nobody can wait for it.
        assert!(!own.0.report(&own.1, ChokepointDetails::default()));
        let waiting =
            std::thread::spawn(move || others.0.report(&others.1, ChokepointDetails::default()));
        std::thread::sleep(std::time::Duration::from_millis(50));
        tell.send(waiting).unwrap();
    }));
    assert!(reporter.report(&defect("same place"), ChokepointDetails::default()));
    assert!(!told.recv().unwrap().join().unwrap());
    assert!(repeat.is_reported() && repeat.was_sent());
    assert!(nested.is_reported() && !nested.was_sent());
    assert_eq!(reports.count(), 1);
}

#[test]
fn a_reporter_can_be_picky_and_stops_when_the_app_quits() {
    let reports = FakeReports::new(true);
    let reporter = reporter("ipc", &reports).only(|error| is_runtime_defect(error.error()));
    assert!(!reporter.report(&error(&json!({})), ChokepointDetails::default()));
    assert!(reporter.report(&defect("defect"), ChokepointDetails::default()));
    reports.quits.store(true, Ordering::SeqCst);
    let late = Caught::named("RangeError", "during quit");
    assert!(!reporter.report(&late, ChokepointDetails::default()));
    assert_eq!(reports.count(), 1);
}

#[test]
fn an_error_with_no_stack_is_known_by_where_it_was_caught() {
    let (here, there) = (
        Caught::named("TypeError", "x"),
        Caught::named("TypeError", "x"),
    );
    assert_ne!(first_frame_of(&here), first_frame_of(&there));
    assert!(first_frame_of(&here).contains("handled_errors.rs"));
}

fn handlers(reports: &Arc<FakeReports>) -> (IpcHandlerReports, Arc<FakeClock>) {
    let clock = FakeClock::at(START);
    let handlers = IpcHandlerReports::new(
        Arc::clone(reports) as Arc<dyn ErrorReports>,
        Arc::clone(&clock) as Arc<dyn Clock>,
    );
    (handlers, clock)
}

#[tokio::test]
async fn a_failed_handler_is_reported_once_with_its_channel() {
    let reports = FakeReports::new(false);
    let (handlers, clock) = handlers(&reports);
    let answer = handlers
        .run_handler("config:get", handlers.begin(), async { Ok("theme") })
        .await;
    assert_eq!(answer.unwrap(), "theme");

    for (ran_for, times) in [(7_000, 1), (10, 1)] {
        let failed = defect("reading 'title' in task Fix Acme billing");
        let began = handlers.begin();
        // This part runs as the handler is called.
        clock.wait(ran_for);
        let handler = std::future::ready(Err::<(), _>(failed.clone()));
        let rejection = handlers
            .run_handler("task:move", began, handler)
            .await
            .unwrap_err();
        assert!(
            rejection.is_same(&failed),
            "nothing was sent, so the error goes on as it is"
        );
        assert_eq!(reports.count(), times);
    }
    let sent = reports.tags(0);
    assert_eq!(sent["source"], "ipc_handler");
    assert_eq!(sent["channel"], "task:move");
    assert_eq!(sent["ran_for"], "5-30s");
    assert!(!reports.text().contains("Acme"));
}

#[tokio::test]
async fn a_rejection_that_was_sent_is_marked() {
    let reports = FakeReports::new(true);
    let (handlers, _clock) = handlers(&reports);
    for _ in 0..2 {
        let failed = defect("handler defect");
        let handler = std::future::ready(Err::<(), _>(failed.clone()));
        let rejection = handlers
            .run_handler("session:resume", handlers.begin(), handler)
            .await
            .unwrap_err();
        assert_eq!(
            rejection.to_string(),
            format!("handler defect{REPORTED_FAILURE_MARKER}")
        );
        assert_eq!(rejection.error().name, failed.error().name);
        assert_eq!(rejection.error().stack, failed.error().stack);
        assert_eq!(failed.to_string(), "handler defect");
    }
    assert_eq!(reports.count(), 1);

    let marked = defect("already sent");
    marked.mark_reported();
    for failed in [
        error(&json!({ "isUserConfiguration": true })),
        Caught::named("AbortError", "aborted"),
        error(&json!({ "code": "ENOTFOUND" })),
        caught(&json!({ "message": "plain text", "code": "ENOTFOUND" })),
        marked,
    ] {
        let handler = std::future::ready(Err::<(), _>(failed.clone()));
        let rejection = handlers
            .run_handler("other", handlers.begin(), handler)
            .await
            .unwrap_err();
        assert!(rejection.is_same(&failed));
    }
    assert_eq!(reports.count(), 1);

    let sent_and_marked = defect(&format!("sent{REPORTED_FAILURE_MARKER}"));
    send(&reports, &sent_and_marked);
    assert!(rejection_to_rethrow(&sent_and_marked).is_same(&sent_and_marked));
}

#[tokio::test]
async fn handlers_have_more_keys_than_other_reporters() {
    let reports = FakeReports::new(true);
    let (handlers, _clock) = handlers(&reports);
    for index in 0..IPC_HANDLER_KEY_CAP + 5 {
        let handler = std::future::ready(Err::<(), _>(defect("defect")));
        let answer = handlers
            .run_handler(&format!("channel:{index}"), handlers.begin(), handler)
            .await;
        assert!(answer.is_err());
    }
    assert_eq!(reports.count(), IPC_HANDLER_KEY_CAP);
}

#[test]
fn a_failed_listener_is_reported() {
    let reports = FakeReports::new(true);
    let (handlers, _clock) = handlers(&reports);
    handlers.listener_failed("window:minimize", &defect("Fix Acme billing"));
    let aborted = Caught::named("AbortError", "aborted");
    handlers.listener_failed("git:diffSubscribe", &aborted);
    assert_eq!(reports.count(), 1);
    let sent = reports.tags(0);
    assert_eq!(sent["channel"], "window:minimize");
    assert_eq!(sent["kind"], "listener");
    assert!(!sent.contains_key("ran_for"));
    assert!(!reports.text().contains("Acme"));
}
