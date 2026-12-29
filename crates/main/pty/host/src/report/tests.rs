//! What decides a report is compared with recordings. The original hands a report to an SDK the recorder
//! refuses, so what goes into one is checked with the cases of `pty-host-report.test.ts`.

use std::sync::atomic::{AtomicUsize, Ordering};

use kangentic_agent_common::files::SystemFiles;
use kangentic_port_fixtures::{Case, load};
use kangentic_remote_link::error::RemoteError;
use tempfile::TempDir;

use super::*;

const HELD_LINE: &str = "[pty-host] event loop held 5 s in pty:data";

fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

#[derive(Default)]
struct Sent(Mutex<Vec<(Caught, ReportDetails)>>);

impl ErrorReports for Sent {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        lock(&self.0).push((error.clone(), details));
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

struct App {
    reports: PtyHostReports,
    sent: Arc<Sent>,
    app_nap_failures: Arc<AtomicUsize>,
    folder: TempDir,
}

fn run_state(is_focused: bool, app_nap: &str) -> Tags {
    let focused = if is_focused { "yes" } else { "no" };
    tags([("app_focused", focused), ("app_nap_activity", app_nap)])
}

fn app_with(run_state: Tags) -> App {
    let sent = Arc::new(Sent::default());
    let app_nap_failures = Arc::new(AtomicUsize::new(0));
    let failures = Arc::clone(&app_nap_failures);
    let reports = PtyHostReports::new(ReportParts {
        reports: sent.clone(),
        run_state_tags: Box::new(move || run_state.clone()),
        note_app_nap_process_failure: Box::new(move || {
            failures.fetch_add(1, Ordering::SeqCst);
        }),
        redact_event_text: Box::new(|text| text.replace("/home/dev", "~")),
        atomic_write_json: Box::new(|file, value| std::fs::write(file, value.to_string())),
        files: Arc::new(SystemFiles),
    });
    App {
        reports,
        sent,
        app_nap_failures,
        folder: tempfile::tempdir().unwrap(),
    }
}

fn app() -> App {
    app_with(run_state(false, "held"))
}

impl App {
    fn sent_count(&self) -> usize {
        lock(&self.sent.0).len()
    }

    fn last(&self) -> (Caught, ReportDetails) {
        lock(&self.sent.0).last().unwrap().clone()
    }

    fn last_context(&self, name: &str, key: &str) -> Value {
        self.last().1.contexts[name][key].clone()
    }

    fn stall_file(&self) -> std::path::PathBuf {
        self.folder.path().join(PTY_HOST_STALL_AT_QUIT_FILE_NAME)
    }

    /// Starts the app after one that left this in the file.
    fn read_back(&self, recorded: &str) {
        std::fs::write(self.stall_file(), recorded).unwrap();
        self.read_last_run();
        assert!(!self.stall_file().exists());
    }

    fn read_last_run(&self) {
        self.reports
            .stall_from_last_run(self.stall_file().to_str().unwrap())
            .unwrap();
    }
}

fn stall(outcome: StallOutcome) -> HeartbeatStall {
    HeartbeatStall {
        unanswered_ms: Number::new(11_000.0),
        outcome,
        answered_after_ms: None,
        timer_late_ms: Number::ZERO,
        in_flight: vec!["spawn".to_owned()],
        stderr_tail: HELD_LINE.to_owned(),
        watchdog_lines_before: Number::ZERO,
        host_app_nap_activity: ProcessAppNapState::Held,
    }
}

/// Each start would send it again.
#[test]
fn a_stall_whose_file_cannot_be_removed_is_not_sent() {
    let app = app();
    app.reports
        .record_stall_at_quit(&app.stall_file(), &stall(StallOutcome::Shutdown))
        .unwrap();
    let read = || {
        app.reports
            .stall_from_last_run(app.stall_file().to_str().unwrap())
    };
    // Another program reads the file and lets nobody remove it.
    #[cfg(windows)]
    let refused = {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        let mut options = std::fs::OpenOptions::new();
        options.read(true).share_mode(FILE_SHARE_READ);
        let _held = options.open(app.stall_file()).unwrap();
        read()
    };
    #[cfg(unix)]
    let refused = {
        use std::os::unix::fs::PermissionsExt;
        let allow = |mode| std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(app.folder.path(), allow(0o500)).unwrap();
        let refused = read();
        std::fs::set_permissions(app.folder.path(), allow(0o700)).unwrap();
        refused
    };
    assert!(refused.is_err());
    assert_eq!(app.sent_count(), 0);
    assert!(app.stall_file().exists());

    read().unwrap();
    assert_eq!(app.sent_count(), 1);
    assert!(!app.stall_file().exists());
}

#[test]
fn a_failure_of_the_host_is_sent_with_its_code_and_without_its_text() {
    let app = app();
    let error = HostError(RemoteError::named(
        "TypeError",
        "could not open C:\\Users\\dev\\fix-acme-billing",
    ));
    app.reports
        .handled_error(HandledErrorCode::OrphanCleanup, &error);
    let (_, details) = app.last();
    assert_eq!(details.tags["source"], "pty_host");
    assert_eq!(details.tags["code"], "orphan_cleanup");
    assert_eq!(details.tags["error_name"], "TypeError");
    assert!(!format!("{details:?}").contains("acme"));
}

#[test]
fn only_a_failure_to_hold_off_app_nap_marks_the_run() {
    let codes = [
        (HandledErrorCode::AppNapLoad, 1),
        (HandledErrorCode::AppNapBegin, 1),
        (HandledErrorCode::AppNapEnd, 1),
        (HandledErrorCode::AppNapCheck, 1),
        (HandledErrorCode::AppNapHolder, 0),
        (HandledErrorCode::PtyKill, 0),
    ];
    for (code, marks) in codes {
        let app = app();
        app.reports
            .handled_error(code, &HostError(RemoteError::new("x")));
        assert_eq!(app.app_nap_failures.load(Ordering::SeqCst), marks, "{code}");
        assert_eq!(app.sent_count(), 1, "{code}");
    }
}

#[test]
fn a_stall_is_sent_once_a_run() {
    let app = app();
    app.reports.heartbeat_stall(&stall(StallOutcome::Answered));
    app.reports.heartbeat_stall(&stall(StallOutcome::Answered));
    assert_eq!(app.sent_count(), 1);
    let (_, details) = app.last();
    assert_eq!(
        details.fingerprint.unwrap(),
        ["pty-host", "heartbeat-stall"]
    );
    assert_eq!(details.tags["code"], "heartbeat_stall");
    assert_eq!(details.tags["outcome"], "answered");
}

#[test]
fn a_stall_carries_the_redacted_lines_of_the_host() {
    let app = app();
    let stderr_tail = format!("{HELD_LINE}\nopened /home/dev/fix-login");
    app.reports.heartbeat_stall(&HeartbeatStall {
        stderr_tail,
        ..stall(StallOutcome::NoAnswer)
    });
    assert_eq!(app.last_context("pty_host", "outcome"), "no_answer");
    assert_eq!(app.last_context("pty_host", "neverAnswered"), true);
    assert_eq!(app.last_context("pty_host", "heldStep"), HELD_LINE);
    let sent_tail = app.last_context("utility_process", "stderrTail");
    assert_eq!(sent_tail, format!("{HELD_LINE}\nopened ~/fix-login"));
}

#[test]
fn a_held_step_is_only_named_from_a_line_of_the_stall() {
    let silent = app();
    silent.reports.heartbeat_stall(&HeartbeatStall {
        stderr_tail: String::new(),
        ..stall(StallOutcome::NoAnswer)
    });
    assert_eq!(
        silent.last_context("utility_process", "stderrTail"),
        "(no stderr captured)"
    );
    assert_eq!(silent.last_context("pty_host", "heldStep"), Value::Null);

    let held_before = app();
    held_before.reports.heartbeat_stall(&HeartbeatStall {
        watchdog_lines_before: Number::new(1.0),
        ..stall(StallOutcome::NoAnswer)
    });
    assert_eq!(
        held_before.last_context("pty_host", "heldStep"),
        Value::Null
    );
}

#[test]
fn the_next_start_reports_a_stall_the_last_run_quit_on() {
    let app = app();
    app.reports
        .record_stall_at_quit(&app.stall_file(), &stall(StallOutcome::Shutdown))
        .unwrap();
    app.read_last_run();
    app.read_last_run();
    assert_eq!(app.sent_count(), 1);
    assert_eq!(app.last().1.tags["outcome"], "shutdown");
    assert_eq!(app.last_context("pty_host", "hostAppNapActivity"), "held");

    // A stall of the new run is still reported.
    app.reports.heartbeat_stall(&stall(StallOutcome::Answered));
    assert_eq!(app.sent_count(), 2);
}

#[test]
fn a_file_no_run_wrote_is_deleted_and_sends_nothing() {
    let app = app();
    app.read_back("{ not json");
    app.read_back("null");
    app.read_back(&json!(stall(StallOutcome::Answered)).to_string());
    assert_eq!(app.sent_count(), 0);
}

#[test]
fn a_recorded_stall_is_read_as_the_original_reads_it() {
    for case in cases("parse-recorded-stall") {
        case.assert_returns(&recorded_stall(&case.argument(0)));
    }
}

#[test]
fn a_stall_may_be_the_systems_when_the_original_says_so() {
    for case in cases("stall-may-be-os-scheduling") {
        let app = app_with(run_state(case.argument(0), &case.argument::<String>(1)));
        let may_be = app
            .reports
            .stall_may_be_os_scheduling(case.argument(2), case.argument(3));
        case.assert_returns(&[may_be, app.reports.app_may_be_descheduled()]);
    }
    for case in cases("is-os-scheduling-stall") {
        let is_stall = app().reports.is_os_scheduling_stall(
            case.argument(0),
            ProcessAppNapState::Held,
            true,
            case.argument(1),
        );
        case.assert_returns(&is_stall);
    }
}

#[test]
fn a_stall_of_the_system_is_logged_with_its_count() {
    for case in cases("os-scheduling-sentences") {
        let answers: Vec<Option<i64>> = case.argument(0);
        let sentences: Vec<String> = (1..)
            .zip(answers)
            .map(|(count, answered)| os_scheduling_sentence(answered, count))
            .collect();
        case.assert_returns(&sentences);
    }
}
