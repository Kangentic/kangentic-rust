//! The cases of `tests/unit/utility-restart-policy.test.ts`, with the texts and numbers it expects.

use super::UtilityCrashCause::{ForkFailed, ReadyTimeout, RequestTimeout};
use super::*;
use crate::Platform;
use crate::utility_process::stderr_tail::StderrTail;
use std::sync::atomic::{AtomicI64, Ordering};

const SERVICE: &str = "kangentic-test-worker";
const DLOPEN_STDERR: &str = "Error: The specified module could not be found.\n\
    \\\\?\\C:\\Users\\dev\\app.asar.unpacked\\onnxruntime_binding.node\n    \
    at Object..node (node:internal/modules/cjs/loader:1921:18) {\n  code: 'ERR_DLOPEN_FAILED'\n}";

struct ManualClock(AtomicI64);

impl Clock for ManualClock {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

#[derive(Default)]
struct Told {
    events: Mutex<Vec<(String, Value)>>,
    reports: Mutex<Vec<HandledError>>,
}

impl Telemetry for Told {
    fn track_event(&self, name: &str, properties: Map<String, Value>) {
        lock(&self.events).push((name.to_owned(), Value::Object(properties)));
    }

    fn report_handled_error(&self, report: HandledError) {
        lock(&self.reports).push(report);
    }

    fn redact_event_text(&self, text: &str) -> String {
        text.replace("acme", "[worktree]")
    }
}

/// Text that can change after the crash was recorded.
#[derive(Default)]
struct Printed(Mutex<String>);

impl StderrSource for Printed {
    fn snapshot(&self) -> String {
        lock(&self.0).clone()
    }
}

fn printed(text: &str) -> Option<Arc<dyn StderrSource>> {
    Some(Arc::new(Printed(Mutex::new(text.to_owned()))))
}

struct Bench {
    policy: UtilityRestartPolicy,
    clock: Arc<ManualClock>,
    told: Arc<Told>,
    run: Arc<UtilityCrashRun>,
    options: UtilityRestartPolicyOptions,
}

impl Bench {
    fn new() -> Self {
        Self::with(|_| {})
    }

    fn with(change: impl FnOnce(&mut UtilityRestartPolicyOptions)) -> Self {
        let clock = Arc::new(ManualClock(AtomicI64::new(1_000)));
        let mut options = UtilityRestartPolicyOptions::new(SERVICE);
        options.clock = clock.clone();
        change(&mut options);
        let (told, run) = (
            Arc::new(Told::default()),
            Arc::new(UtilityCrashRun::default()),
        );
        Self {
            policy: UtilityRestartPolicy::new(options.clone(), told.clone(), run.clone()),
            clock,
            told,
            run,
            options,
        }
    }

    /// Another policy in the same run of the app.
    fn rebuilt(
        &self,
        change: impl FnOnce(&mut UtilityRestartPolicyOptions),
    ) -> UtilityRestartPolicy {
        let mut options = self.options.clone();
        change(&mut options);
        UtilityRestartPolicy::new(options, self.told.clone(), self.run.clone())
    }

    fn advance(&self, milliseconds: i64) {
        self.clock.0.fetch_add(milliseconds, Ordering::SeqCst);
    }

    fn exit(&self, code: i64) {
        self.policy.record_crash(Some(code), None, None);
    }

    fn fail(&self, detail: UtilityCrashDetail) {
        self.policy.record_crash(None, None, Some(detail));
        self.advance(4_000);
    }

    fn exits(&self, count: usize, code: i64) {
        for _ in 0..count {
            self.exit(code);
            self.advance(4_000);
        }
    }

    fn reports(&self) -> Vec<HandledError> {
        lock(&self.told.reports).clone()
    }

    fn events(&self) -> Vec<Value> {
        lock(&self.told.events)
            .iter()
            .map(|(name, properties)| {
                assert_eq!(name, "utility_worker_crashed");
                properties.clone()
            })
            .collect()
    }

    fn crashes(&self) -> Value {
        self.reports()[0].contexts["utility_process"]["crashes"].clone()
    }

    fn description(&self) -> Option<String> {
        self.policy.last_crash_description()
    }
}

fn detail(cause: UtilityCrashCause) -> UtilityCrashDetail {
    UtilityCrashDetail::new(cause)
}

fn unanswered(method: &str, pending: &[&str]) -> UtilityCrashDetail {
    UtilityCrashDetail {
        method: Some(method.to_owned()),
        pending_methods: pending.iter().map(|name| (*name).to_owned()).collect(),
        ..detail(RequestTimeout)
    }
}

#[test]
fn waits_longer_after_each_crash() {
    let bench = Bench::new();
    assert!(bench.policy.may_spawn());
    bench.exit(1);
    bench.advance(999);
    assert!(!bench.policy.may_spawn());
    bench.advance(1);
    assert!(bench.policy.may_spawn());
    bench.exit(1);
    bench.advance(4_999);
    assert!(!bench.policy.may_spawn());
    bench.advance(1);
    assert!(bench.policy.may_spawn());
}

#[test]
fn gives_up_at_the_cap_until_the_window_was_quiet() {
    let bench = Bench::new();
    bench.exits(2, 1);
    assert!(!bench.policy.exhausted());
    bench.exit(1);
    assert!(bench.policy.exhausted() && !bench.policy.may_spawn());
    bench.advance(299_999);
    assert!(bench.policy.exhausted());
    bench.advance(1);
    assert!(!bench.policy.exhausted() && bench.policy.may_spawn());
    assert_eq!(bench.description(), None);
    bench.fail(detail(ReadyTimeout));
    bench.fail(detail(ReadyTimeout));
    bench.fail(detail(ReadyTimeout));
    // The report goes out again for a second window. The events are once per run.
    assert_eq!(bench.reports().len(), 2);
    assert_eq!(bench.events().len(), 2);
    assert_eq!(
        bench.reports()[1].contexts["utility_process"]["crashes"],
        json!(["ready_timeout", "ready_timeout", "ready_timeout"])
    );
}

#[test]
fn tells_the_first_crash_and_the_last_one_once() {
    let bench = Bench::new();
    bench.exits(2, 9);
    assert_eq!(
        bench.events(),
        [json!({ "service": SERVICE, "exitCode": 9, "cause": "exit", "phase": "first" })]
    );
    assert!(bench.reports().is_empty());
    bench.exits(4, 137);
    assert_eq!(
        bench.events()[1..],
        [json!({ "service": SERVICE, "exitCode": 137, "cause": "exit", "phase": "latched" })]
    );
    assert_eq!(
        bench.reports(),
        [HandledError {
            message: format!("{SERVICE} worker exited repeatedly (exit code 137)"),
            tags: [
                ("source", "utility_process"),
                ("service", SERVICE),
                ("exitCode", "137"),
                ("crashCount", "3"),
                ("cause", "exit"),
            ]
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .into(),
            contexts: Map::from_iter([(
                "utility_process".to_owned(),
                json!({
                    "service": SERVICE,
                    "exitCode": 137,
                    "crashCount": 3,
                    "stderrTail": "(no stderr captured)",
                    "crashes": ["exit code=9", "exit code=9", "exit code=137"],
                })
            )]),
            fingerprint: ["utility-process-latched", SERVICE, "exit"]
                .map(str::to_owned)
                .to_vec(),
        }]
    );
}

#[test]
fn shares_what_was_told_between_policies_of_one_service_only() {
    let bench = Bench::new();
    bench.exit(1);
    bench.rebuilt(|_| {}).record_crash(Some(1), None, None);
    assert_eq!(bench.events().len(), 1);
    let other = bench.rebuilt(|options| options.service = "kangentic-other-worker".to_owned());
    other.record_crash(None, None, Some(detail(ForkFailed)));
    assert_eq!(
        bench.events()[1],
        json!({ "service": "kangentic-other-worker", "exitCode": -1, "cause": "fork_failed", "phase": "first" })
    );
}

#[test]
fn lists_what_each_crash_of_the_window_was() {
    let bench = Bench::new();
    bench.fail(unanswered(
        "projects.summaries",
        &["transcript.usage", "index.rebuild", "transcript.usage"],
    ));
    bench.exits(1, 1);
    bench.fail(unanswered("projects.summaries", &["summary.candidates"]));
    assert_eq!(
        bench.crashes(),
        json!([
            "request_timeout method=projects.summaries pending=transcript.usage(2),index.rebuild",
            "exit code=1",
            "request_timeout method=projects.summaries pending=summary.candidates",
        ])
    );
    let report = &bench.reports()[0];
    assert_eq!(
        report.message,
        format!("{SERVICE} worker exited repeatedly (exit code unknown)")
    );
    assert_eq!(
        (&*report.tags["cause"], &*report.tags["exitCode"]),
        ("request_timeout", "unknown")
    );
}

#[test]
fn says_how_late_the_timers_were_and_whether_the_worker_ran() {
    let bench = Bench::new();
    bench.fail(UtilityCrashDetail {
        spawned: Some(false),
        ready_timer_late: Some(LateTimerBucket::OnTime),
        worker_not_scheduled: Some(false),
        app_nap_activity: Some(ProcessAppNapState::Unreported),
        ..detail(ReadyTimeout)
    });
    bench.fail(UtilityCrashDetail {
        request_timer_late: Some(LateTimerBucket::OnTime),
        worker_not_scheduled: Some(true),
        app_nap_activity: Some(ProcessAppNapState::Held),
        ..unanswered("projects.summaries", &[])
    });
    bench.fail(UtilityCrashDetail {
        spawned: Some(true),
        ready_timer_late: Some(LateTimerBucket::OneToFiveSeconds),
        ..detail(ReadyTimeout)
    });
    assert_eq!(
        bench.crashes(),
        json!([
            "ready_timeout spawned=no ready_timer_late=on_time worker_gap=no app_nap=unreported",
            "request_timeout method=projects.summaries request_timer_late=on_time worker_gap=yes app_nap=held",
            "ready_timeout spawned=yes ready_timer_late=1-5s",
        ])
    );
    let report = &bench.reports()[0];
    assert_eq!(
        (&*report.tags["spawned"], &*report.tags["ready_timer_late"]),
        ("yes", "1-5s")
    );
    assert!(!report.tags.contains_key("request_timer_late"));
    assert_eq!(
        report.contexts["utility_process"].get("appNapActivity"),
        None
    );
}

#[test]
fn describes_the_newest_crash_in_words() {
    let bench = Bench::with(|options| options.max_crashes = 10);
    assert_eq!(bench.description(), None);
    bench.fail(unanswered("projects.summaries", &[]));
    assert_eq!(
        bench.description().unwrap(),
        "did not answer projects.summaries in time"
    );
    bench.fail(detail(RequestTimeout));
    assert_eq!(bench.description().unwrap(), "did not answer in time");
    let stderr = printed(
        "node:internal/modules/cjs/loader:1228\n  throw err;\n\nError: sqlite-vec failed to load",
    );
    bench
        .policy
        .record_crash(None, stderr, Some(detail(ReadyTimeout)));
    assert_eq!(
        bench.description().unwrap(),
        "did not start in time: Error: sqlite-vec failed to load"
    );
    bench.fail(detail(ForkFailed));
    assert_eq!(
        bench.description().unwrap(),
        "failed to start: Error: sqlite-vec failed to load"
    );
    bench.policy.reset();
    assert_eq!(bench.description(), None);
    bench.exit(3);
    assert_eq!(bench.description().unwrap(), "exited with code 3");
    bench.policy.record_crash(None, None, None);
    assert_eq!(bench.description().unwrap(), "exited with code unknown");
}

#[test]
fn logs_each_crash_with_what_the_worker_printed() {
    let bench = Bench::new();
    let record = |cause, stderr| CrashRecord {
        detail: detail(cause),
        exit_code: None,
        stderr,
    };
    assert_eq!(
        bench.policy.log_line(&record(ReadyTimeout, None), 2),
        "[utility-process] kangentic-test-worker did not start in time (crash 2 of 3) (no stderr captured)"
    );
    bench.policy.record_crash(Some(9), printed("boom"), None);
    assert_eq!(
        bench.policy.log_line(&record(ForkFailed, None), 1),
        "[utility-process] kangentic-test-worker failed to start (crash 1 of 3) \nboom"
    );
}

#[test]
fn puts_a_held_loop_on_the_crash_it_belongs_to_and_redacts_it() {
    let bench = Bench::new();
    let late = Arc::new(Printed::default());
    bench
        .policy
        .record_crash(None, Some(late.clone()), Some(detail(RequestTimeout)));
    let two_lines = "[w] event loop held 5 s in a\n[w] event loop held 5 s in acme\nError: other\n";
    *lock(&late.0) = two_lines.to_owned();
    bench.fail(detail(ForkFailed));
    bench.policy.record_crash(Some(1), printed(""), None);
    assert_eq!(
        bench.crashes(),
        json!([
            "request_timeout watchdog=\"[w] event loop held 5 s in [worktree]\"",
            "fork_failed",
            "exit code=1",
        ])
    );
    let context = &bench.reports()[0].contexts["utility_process"];
    assert_eq!(
        context["stderrTail"],
        "[w] event loop held 5 s in a\n[w] event loop held 5 s in [worktree]\nError: other\n"
    );
}

#[test]
fn reports_the_first_crash_once_for_a_service_that_asks() {
    let bench = Bench::with(|options| options.report_first_crash = true);
    bench.exits(2, 1);
    let reports = bench.reports();
    assert_eq!(reports.len(), 1);
    assert_eq!(
        reports[0].message,
        format!("{SERVICE} worker exited (exit code 1)")
    );
    assert_eq!(
        (&*reports[0].tags["phase"], &*reports[0].tags["crashCount"]),
        ("first", "1")
    );
    assert_eq!(
        reports[0].fingerprint,
        ["utility-process-first-crash", SERVICE, "exit"]
    );
    bench.exit(1);
    assert_eq!(
        bench.reports()[1].fingerprint,
        ["utility-process-latched", SERVICE, "exit"]
    );
    bench.rebuilt(|_| {}).record_crash(Some(1), None, None);
    assert_eq!(bench.reports().len(), 2);
}

#[test]
fn reports_only_giving_up_when_the_first_crash_does_that() {
    let bench = Bench::with(|options| {
        options.report_first_crash = true;
        options.max_crashes = 1;
    });
    bench.exit(1);
    bench.advance(300_000);
    bench.exit(1);
    let kinds: Vec<String> = bench
        .reports()
        .iter()
        .map(|report| report.fingerprint[0].clone())
        .collect();
    assert_eq!(
        kinds,
        ["utility-process-latched", "utility-process-latched"]
    );
    assert!(!bench.reports()[0].tags.contains_key("phase"));
}

#[test]
fn gives_up_for_the_run_when_a_native_module_cannot_load() {
    let bench = Bench::with(|options| {
        options.latch_on_load_failure = true;
        options.report_first_crash = true;
        options.max_crashes = 1;
    });
    bench
        .policy
        .record_crash(Some(1), printed(DLOPEN_STDERR), None);
    bench.advance(3_000_000);
    bench.policy.reset();
    let rebuilt = bench.rebuilt(|_| {});
    rebuilt.record_crash(Some(1), printed(DLOPEN_STDERR), None);
    for policy in [&bench.policy, &rebuilt] {
        assert!(policy.load_failed() && policy.exhausted() && !policy.may_spawn());
        assert_eq!(
            policy.last_crash_description().unwrap(),
            "exited with code 1: Error: The specified module could not be found."
        );
    }
    let reports = bench.reports();
    assert_eq!(reports.len(), 1);
    assert_eq!(
        reports[0].message,
        format!("{SERVICE} worker could not load a native module (ERR_DLOPEN_FAILED)")
    );
    assert_eq!(
        reports[0].fingerprint,
        [
            "handled-env",
            "utility-process-load-failed",
            SERVICE,
            "ERR_DLOPEN_FAILED"
        ]
    );
    let tags: Vec<&str> = reports[0].tags.keys().map(String::as_str).collect();
    assert_eq!(
        tags,
        [
            "source",
            "service",
            "exitCode",
            "crashCount",
            "cause",
            "code"
        ]
    );
    assert_eq!(reports[0].tags["crashCount"], "1");
    let context = reports[0].contexts["utility_process"].as_object().unwrap();
    let keys: Vec<&str> = context.keys().map(String::as_str).collect();
    assert_eq!(keys, ["service", "exitCode", "crashCount", "stderrTail"]);
    let phases: Vec<Value> = bench
        .events()
        .iter()
        .map(|event| event["phase"].clone())
        .collect();
    assert_eq!(phases, ["first", "latched"]);
    // One that did not ask goes on as before.
    let plain = bench.rebuilt(|options| options.latch_on_load_failure = false);
    assert!(!plain.load_failed() && plain.may_spawn());
}

#[test]
fn sees_a_load_failure_that_is_printed_after_the_crash() {
    let bench = Bench::with(|options| options.latch_on_load_failure = true);
    let late = Arc::new(Printed::default());
    bench.policy.record_crash(Some(1), Some(late.clone()), None);
    assert!(!bench.policy.exhausted());
    *lock(&late.0) = DLOPEN_STDERR.to_owned();
    assert!(!bench.policy.may_spawn());
    assert_eq!(bench.reports()[0].fingerprint[0], "handled-env");
    let other = Bench::with(|options| options.latch_on_load_failure = true);
    other
        .policy
        .record_crash(Some(1), printed("Error: Cannot find module 'sharp'"), None);
    other.advance(1_000);
    assert!(!other.policy.load_failed() && other.policy.may_spawn());
}

/// Lets the tasks that wait for a stream run.
async fn settle() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test(start_paused = true)]
async fn counts_at_once_and_reports_when_the_stderr_has_ended() {
    let bench = Bench::new();
    bench.exits(2, 1);
    let open_tail = || {
        let tail = StderrTail::new("/home/dev", Platform::Linux);
        tail.mark_stream_open();
        tail
    };
    let latching = open_tail();
    bench
        .policy
        .record_crash(Some(137), Some(Arc::new(latching.clone())), None);
    let after_latch = open_tail();
    bench.policy.record_crash(
        None,
        Some(Arc::new(after_latch)),
        Some(detail(RequestTimeout)),
    );
    settle().await;
    assert!(bench.policy.exhausted());
    assert_eq!(bench.events()[1]["exitCode"], 137);
    assert!(bench.reports().is_empty());
    latching.append(b"Fatal: out of memory in onnxruntime\n");
    latching.mark_stream_ended();
    settle().await;
    let reports = bench.reports();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].tags["crashCount"], "3");
    assert_eq!(
        reports[0].contexts["utility_process"]["stderrTail"],
        "Fatal: out of memory in onnxruntime"
    );
    assert_eq!(
        bench.crashes(),
        json!(["exit code=1", "exit code=1", "exit code=137"])
    );
}

#[tokio::test(start_paused = true)]
async fn reports_at_the_bound_when_the_stderr_never_ends() {
    let bench = Bench::with(|options| options.max_crashes = 1);
    let tail = StderrTail::new("/home/dev", Platform::Linux);
    tail.mark_stream_open();
    bench
        .policy
        .record_crash(Some(1), Some(Arc::new(tail)), None);
    tokio::time::sleep(STDERR_DRAIN_BOUND - Duration::from_millis(1)).await;
    assert!(bench.reports().is_empty());
    tokio::time::sleep(Duration::from_millis(2)).await;
    assert_eq!(bench.reports().len(), 1);
}
