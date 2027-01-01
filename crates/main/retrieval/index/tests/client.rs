//! The app's side of the search worker. The cases are those of the original's `retrieval-client.test.ts` and
//! `retrieval-crash-report.test.ts`. No process starts: the test plays the worker.

use std::io;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::telemetry::{HandledError, Telemetry};
use kangentic_agent_common::utility_process::restart_policy::{
    UtilityCrashCause, UtilityCrashDetail, UtilityRestartPolicy, UtilityRestartPolicyOptions,
};
use kangentic_analytics::analytics::caught::Caught as ReportedError;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_analytics::analytics::usage::FirstRunAfterUpdate;
use kangentic_config::outside::Later;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_retrieval_index::worker::calls::{CallError, CallTimeout, RetrievalCalls};
use kangentic_retrieval_index::worker::retrieval_client::{
    CHECKPOINT_HOLD_MAX, INTERACTIVE_TIMEOUT, READY_TIMEOUT, RetrievalApp, RetrievalClient,
    RetrievalClientParts, RetrievalEvent, RetrievalEvents, RetrievalWorkerEvent,
    RetrievalWorkerLauncher, RetrievalWorkerProcess, StartedRetrievalWorker, WaitBeforeWorker,
    WriteLockProbe, retrieval_policy_options,
};
use kangentic_retrieval_index::worker::worker_messages::{ToWorkerMessage, write_hold_message_for};
use serde_json::{Map, Value, json};
use tokio::io::{AsyncWriteExt, DuplexStream};
use tokio::runtime::Handle;
use tokio::sync::mpsc::{self, UnboundedSender};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use kangentic_port_fixtures::Log;

/// The paused clock of the test, and how much further the time of day went while the app was held up.
struct TestClock {
    start: Instant,
    held_ms: AtomicI64,
    /// Runs when the time is asked for next: what happens between a timer and what it does.
    at_next_reading: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Clock for TestClock {
    fn now_ms(&self) -> i64 {
        let happens = self.at_next_reading.lock().unwrap().take();
        if let Some(happens) = happens {
            happens();
        }
        let passed = i64::try_from(self.start.elapsed().as_millis()).unwrap();
        1_800_000_000_000 + passed + self.held_ms.load(Ordering::Relaxed)
    }
}

struct FakeWorker {
    posted: Mutex<Vec<Value>>,
    kills: Mutex<usize>,
    events: UnboundedSender<RetrievalWorkerEvent>,
    stderr: tokio::sync::Mutex<DuplexStream>,
}

impl RetrievalWorkerProcess for FakeWorker {
    fn post(&self, message: ToWorkerMessage) {
        self.posted
            .lock()
            .unwrap()
            .push(serde_json::to_value(message).unwrap());
    }

    fn kill(&self) {
        *self.kills.lock().unwrap() += 1;
    }
}

/// Lets every task that can go on do so.
async fn settle() {
    for _ in 0..40 {
        tokio::task::yield_now().await;
    }
}

async fn advance(time: Duration) {
    settle().await;
    tokio::time::advance(time).await;
    settle().await;
}

impl FakeWorker {
    async fn says(&self, message: Value) {
        let message = serde_json::from_value(message).unwrap();
        self.events
            .send(RetrievalWorkerEvent::Message(message))
            .unwrap();
        settle().await;
    }

    async fn is_ready(&self) {
        self.says(json!({ "type": "ready" })).await;
    }

    async fn exits(&self, code: i64) {
        // Nobody listens to one that was replaced and has exited.
        let _ = self.events.send(RetrievalWorkerEvent::Exited(Some(code)));
        settle().await;
    }

    async fn prints(&self, line: &str) {
        let line = format!("{line}\n");
        self.stderr
            .lock()
            .await
            .write_all(line.as_bytes())
            .await
            .unwrap();
        settle().await;
    }

    async fn is_held_in(&self, step: &str) {
        self.prints(&format!("[retrieval-worker] event loop held 5 s in {step}"))
            .await;
    }

    async fn was_not_scheduled(&self) {
        self.prints("[retrieval-worker] process not scheduled for 6 s")
            .await;
    }

    /// The messages of one type.
    fn sent(&self, kind: &str) -> Vec<Value> {
        let posted = self.posted.lock().unwrap();
        posted
            .iter()
            .filter(|message| message["type"] == kind)
            .cloned()
            .collect()
    }

    fn kills(&self) -> usize {
        *self.kills.lock().unwrap()
    }

    /// Answers the newest request.
    async fn answers(&self, result: Value) {
        let id = self.sent("request").last().unwrap()["id"].clone();
        self.says(json!({ "type": "reply", "id": id, "ok": true, "result": result }))
            .await;
    }

    async fn fails(&self, failure: Value) {
        let mut reply = json!({ "type": "reply", "ok": false });
        reply["id"] = self.sent("request").last().unwrap()["id"].clone();
        for (name, value) in failure.as_object().unwrap() {
            reply[name] = value.clone();
        }
        self.says(reply).await;
    }
}

#[derive(Default)]
struct FakeLauncher {
    workers: Mutex<Vec<Arc<FakeWorker>>>,
    /// How many starts fail before one works.
    failures: Mutex<usize>,
    /// The next workers can be heard from no more, without ever saying that they ended.
    hangs_up: AtomicBool,
}

impl RetrievalWorkerLauncher for FakeLauncher {
    fn launch(&self) -> io::Result<StartedRetrievalWorker> {
        let mut failures = self.failures.lock().unwrap();
        if *failures > 0 {
            *failures -= 1;
            return Err(io::Error::other("spawn failed"));
        }
        let (events, receiver) = mpsc::unbounded_channel();
        let (stderr, reader) = tokio::io::duplex(16 * 1024);
        let worker = Arc::new(FakeWorker {
            posted: Mutex::default(),
            kills: Mutex::default(),
            events,
            stderr: tokio::sync::Mutex::new(stderr),
        });
        self.workers.lock().unwrap().push(Arc::clone(&worker));
        let receiver = if self.hangs_up.load(Ordering::Relaxed) {
            mpsc::unbounded_channel().1
        } else {
            receiver
        };
        Ok(StartedRetrievalWorker {
            process: worker,
            events: receiver,
            stderr: Some(Box::new(reader)),
        })
    }
}

#[derive(Default)]
struct FakeTelemetry {
    reports: Mutex<Vec<HandledError>>,
    tracked: Mutex<Vec<Value>>,
}

impl Telemetry for FakeTelemetry {
    fn track_event(&self, name: &str, properties: Map<String, Value>) {
        assert_eq!(name, "utility_worker_crashed");
        self.tracked.lock().unwrap().push(Value::Object(properties));
    }

    fn report_handled_error(&self, report: HandledError) {
        self.reports.lock().unwrap().push(report);
    }

    fn redact_event_text(&self, text: &str) -> String {
        text.to_owned()
    }
}

/// The reports, as the message, the tags, the fingerprint and the level.
#[derive(Default)]
struct FakeReports(Mutex<Vec<Value>>);

impl ErrorReports for FakeReports {
    fn report_handled_error(&self, error: &ReportedError, details: ReportDetails) -> bool {
        assert!(details.contexts.is_empty());
        let tags: Map<String, Value> = details
            .tags
            .iter()
            .map(|(name, value)| (name.clone(), json!(value)))
            .collect();
        self.0.lock().unwrap().push(json!({
            "message": error.error().message,
            "tags": tags,
            "fingerprint": details.fingerprint,
            "level": details.level.as_str(),
        }));
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

struct FakeApp {
    is_unfocused: AtomicBool,
    may_be_descheduled: AtomicBool,
    first_run: Mutex<FirstRunAfterUpdate>,
    noted: Mutex<Vec<String>>,
    /// Runs when the client next asks whether the worker may be left unrun.
    at_question: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl RetrievalApp for FakeApp {
    fn is_unfocused(&self) -> bool {
        self.is_unfocused.load(Ordering::Relaxed)
    }

    fn may_be_descheduled(&self) -> bool {
        let happens = self.at_question.lock().unwrap().take();
        if let Some(happens) = happens {
            happens();
        }
        self.may_be_descheduled.load(Ordering::Relaxed)
    }

    fn note_app_nap_failure(&self) {
        self.noted.lock().unwrap().push("app nap failed".to_owned());
    }

    fn first_run_after_update(&self) -> FirstRunAfterUpdate {
        *self.first_run.lock().unwrap()
    }

    fn record_sync_span(&self, label: &str, ms: f64) {
        self.noted
            .lock()
            .unwrap()
            .push(format!("{label} took {ms}"));
    }

    fn record_write_hold(&self, held_ms: f64) {
        self.noted
            .lock()
            .unwrap()
            .push(format!("held for {held_ms}"));
    }
}

/// What the test's policy is told to make it give up.
const FILLER: i64 = 99;

struct Setup {
    client: RetrievalClient,
    launcher: Arc<FakeLauncher>,
    clock: Arc<TestClock>,
    policy: UtilityRestartPolicy,
    telemetry: Arc<FakeTelemetry>,
    reports: Arc<FakeReports>,
    app: Arc<FakeApp>,
}

type Answer = JoinHandle<Result<Value, CallError>>;

const METHOD: &str = "projects.summaries";

impl Setup {
    /// One that starts the next worker at once after a crash.
    fn new() -> Self {
        Self::with_policy(20, vec![0])
    }

    fn with_policy(max_crashes: usize, backoff_ms: Vec<i64>) -> Self {
        Self::with_wait(max_crashes, backoff_ms, Arc::new(|| None))
    }

    fn with_wait(max_crashes: usize, backoff_ms: Vec<i64>, wait_before: WaitBeforeWorker) -> Self {
        Self::build(max_crashes, backoff_ms, wait_before, true)
    }

    fn build(
        max_crashes: usize,
        backoff_ms: Vec<i64>,
        wait_before: WaitBeforeWorker,
        is_packaged: bool,
    ) -> Self {
        let clock = Arc::new(TestClock {
            start: Instant::now(),
            held_ms: AtomicI64::new(0),
            at_next_reading: Mutex::default(),
        });
        let telemetry = Arc::new(FakeTelemetry::default());
        let options = UtilityRestartPolicyOptions {
            max_crashes,
            backoff_ms,
            clock: Arc::clone(&clock) as _,
            ..UtilityRestartPolicyOptions::new("test-retrieval")
        };
        let policy =
            UtilityRestartPolicy::new(options, Arc::clone(&telemetry) as _, Arc::default());
        let launcher = Arc::new(FakeLauncher::default());
        let reports = Arc::new(FakeReports::default());
        let app = Arc::new(FakeApp {
            is_unfocused: AtomicBool::new(false),
            may_be_descheduled: AtomicBool::new(false),
            first_run: Mutex::new(FirstRunAfterUpdate::Unknown),
            noted: Mutex::default(),
            at_question: Mutex::default(),
        });
        let parts = RetrievalClientParts {
            launcher: Arc::clone(&launcher) as _,
            wait_before,
            restart_policy: policy.clone(),
            clock: Arc::clone(&clock) as _,
            reports: Arc::clone(&reports) as _,
            app: Arc::clone(&app) as _,
            projects_dir: "/mock/projects".to_owned(),
            home_directory: "/home/dev".to_owned(),
            platform: Platform::Linux,
            // Its stderr is not printed again.
            is_packaged,
            is_checkpoint_hold_line: |line| {
                ["db:checkpoint-tick", "db:checkpoint-after-write"]
                    .iter()
                    .any(|label| line.trim_end().ends_with(&format!(" in {label}")))
            },
        };
        Self {
            client: RetrievalClient::new(parts, Handle::current()),
            launcher,
            clock,
            policy,
            telemetry,
            reports,
            app,
        }
    }

    async fn ask_for(&self, method: &'static str, timeout: CallTimeout) -> Answer {
        let answer = tokio::spawn(
            self.client
                .send(method, json!({ "projectIds": [] }), timeout),
        );
        settle().await;
        answer
    }

    async fn ask(&self) -> Answer {
        self.ask_for(METHOD, CallTimeout::Interactive).await
    }

    /// Asks for work with no time limit, so that only the worker's start has one.
    async fn ask_patiently(&self) -> Answer {
        self.ask_for(METHOD, CallTimeout::Never).await
    }

    fn started(&self) -> usize {
        self.launcher.workers.lock().unwrap().len()
    }

    fn worker(&self) -> Arc<FakeWorker> {
        Arc::clone(self.launcher.workers.lock().unwrap().last().unwrap())
    }

    /// A worker that is ready, with one call of the background under way.
    async fn ready_worker(&self) -> Arc<FakeWorker> {
        self.ask_patiently().await;
        let worker = self.worker();
        worker.is_ready().await;
        worker
    }

    /// One that started and says nothing.
    async fn silent_worker(&self) -> (Answer, Arc<FakeWorker>) {
        let answer = self.ask_patiently().await;
        let worker = self.worker();
        worker.events.send(RetrievalWorkerEvent::Spawned).unwrap();
        settle().await;
        (answer, worker)
    }

    /// The app does not run for a while: the time goes on and no timer fires.
    fn is_held(&self, ms: i64) {
        self.clock.held_ms.fetch_add(ms, Ordering::Relaxed);
    }

    fn has_crashed(&self) -> bool {
        self.policy.last_crash_description().is_some()
    }

    /// Every crash as one line of a report. It makes the policy give up, so it is the last thing a test asks.
    fn crashes(&self) -> Vec<String> {
        while !self.policy.exhausted() {
            let filler = UtilityCrashDetail::new(UtilityCrashCause::Exit);
            self.policy.record_crash(Some(FILLER), None, Some(filler));
        }
        let reports = self.telemetry.reports.lock().unwrap();
        let context = &reports.last().unwrap().contexts["utility_process"];
        let lines = context["crashes"].as_array().unwrap().iter();
        lines
            .map(|line| line.as_str().unwrap().to_owned())
            .filter(|line| !line.contains(&format!("code={FILLER}")))
            .collect()
    }

    fn events(&self) -> Arc<Mutex<Vec<&'static str>>> {
        let events: Arc<Mutex<Vec<&'static str>>> = Arc::default();
        let heard = Arc::clone(&events);
        self.client.listen(Arc::new(move |event| {
            heard.lock().unwrap().push(match event {
                RetrievalEvent::Ready => "ready",
                RetrievalEvent::Respawned => "respawned",
                RetrievalEvent::Down => "down",
                RetrievalEvent::GraphChanged { .. } => "changed",
                RetrievalEvent::GraphProgress { .. } => "progress",
            });
        }));
        events
    }

    fn reported(&self) -> Vec<Value> {
        self.reports.0.lock().unwrap().clone()
    }
}

/// Why a call had no answer, when the worker was not there for it.
async fn refusal(answer: Answer) -> String {
    match answer.await.unwrap() {
        Err(CallError::Unavailable(reason)) => reason,
        other => format!("not refused: {other:?}"),
    }
}

const NOT_IN_TIME: &str = "The retrieval worker did not answer projects.summaries in time";
const NOT_STARTED: &str = "The retrieval worker did not start in time";

#[tokio::test(start_paused = true)]
async fn holds_a_call_until_the_worker_is_ready() {
    let setup = Setup::new();
    let answer = setup.ask().await;
    let worker = setup.worker();
    let init = json!({ "type": "init", "projectsDir": "/mock/projects", "appNapHeld": false });
    assert_eq!(worker.sent("init"), [init]);
    assert!(worker.sent("request").is_empty());

    worker.is_ready().await;
    let requests = worker.sent("request");
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0]["method"], METHOD);
    assert_eq!(requests[0]["params"], json!({ "projectIds": [] }));
    let rows = json!([{ "projectId": "project-1", "conversations": 3 }]);
    worker.answers(rows.clone()).await;
    assert_eq!(answer.await.unwrap(), Ok(rows));

    // Every call that waited goes out. Those without a time limit go first, each group in the order they came.
    let setup = Setup::new();
    setup.ask_for("first", CallTimeout::Interactive).await;
    setup.ask_for("second", CallTimeout::Never).await;
    setup.ask_for("third", CallTimeout::Interactive).await;
    setup.ask_for("fourth", CallTimeout::Never).await;
    setup.worker().is_ready().await;
    setup.ask_for("fifth", CallTimeout::Interactive).await;
    let requests = setup.worker().sent("request");
    let methods: Vec<&Value> = requests.iter().map(|request| &request["method"]).collect();
    assert_eq!(methods, ["second", "fourth", "first", "third", "fifth"]);
}

/// Not in the original, which has asked the login shell before anything can call.
#[tokio::test(start_paused = true)]
async fn starts_no_worker_before_it_may_and_loses_no_call() {
    let may_start = Arc::new(tokio::sync::Semaphore::new(0));
    let told = Arc::clone(&may_start);
    let wait: WaitBeforeWorker = Arc::new(move || {
        let told = Arc::clone(&told);
        let waits = told.available_permits() == 0;
        waits.then(|| -> Later<()> { Box::pin(async move { drop(told.acquire().await) }) })
    });
    let setup = Setup::with_wait(20, vec![0], wait);
    // Nobody waits for the first one.
    drop(setup.client.send("first", json!({}), CallTimeout::Never));
    let answer = setup.ask().await;
    assert_eq!(setup.started(), 0);

    may_start.add_permits(1);
    settle().await;
    assert_eq!(setup.started(), 1);
    let worker = setup.worker();
    worker.is_ready().await;
    assert_eq!(worker.sent("request").len(), 2);
    let last = worker.sent("request").pop().unwrap();
    assert_eq!(last["method"], METHOD);
    worker.answers(json!([])).await;
    assert_eq!(answer.await.unwrap(), Ok(json!([])));
}

#[tokio::test(start_paused = true)]
async fn passes_on_what_a_method_failed_with() {
    let setup = Setup::new();
    let answer = setup.ask().await;
    setup.worker().is_ready().await;
    let failure = json!({ "error": "disk I/O error", "errorName": "SqliteError", "errorCode": "SQLITE_IOERR" });
    setup.worker().fails(failure).await;
    let Err(CallError::Failed(failure)) = answer.await.unwrap() else {
        unreachable!()
    };
    assert_eq!(failure.message, "disk I/O error");
    assert_eq!(failure.name.as_deref(), Some("SqliteError"));
    assert_eq!(failure.code.as_deref(), Some("SQLITE_IOERR"));
}

#[tokio::test(start_paused = true)]
async fn reports_a_defect_of_a_method_once_and_without_its_words() {
    let setup = Setup::new();
    let worker = setup.ready_worker().await;
    let defect = json!({
        "error": "Cannot read properties of undefined (reading 'Fix Acme billing')",
        "errorName": "TypeError",
    });
    let broken = json!({
        "error": "database disk image is malformed", "errorName": "SqliteError", "errorCode": "SQLITE_CORRUPT",
    });
    for (method, failure) in [
        ("project.close", &defect),
        ("project.close", &defect),
        (METHOD, &broken),
        // Refused on purpose, or gone: no defect.
        (METHOD, &json!({ "error": "The project is closed." })),
        (
            METHOD,
            &json!({ "error": "ENOENT: no such file", "errorName": "Error", "errorCode": "ENOENT" }),
        ),
    ] {
        let answer = setup.ask_for(method, CallTimeout::Interactive).await;
        worker.fails(failure.clone()).await;
        assert!(matches!(answer.await.unwrap(), Err(CallError::Failed(_))));
    }
    worker.exits(1).await;
    assert_eq!(
        setup.reported(),
        [
            json!({
                "message": "Handled retrieval_call failure: TypeError",
                "tags": { "method": "project.close", "source": "retrieval_call", "error_name": "TypeError" },
                "fingerprint": ["retrieval-call", "project.close", "TypeError", "none"],
                "level": "error",
            }),
            json!({
                "message": "Handled retrieval_call failure: SqliteError",
                "tags": { "method": METHOD, "source": "retrieval_call", "error_name": "SqliteError",
                          "errno": "SQLITE_CORRUPT" },
                "fingerprint": ["retrieval-call", METHOD, "SqliteError", "SQLITE_CORRUPT"],
                "level": "error",
            }),
        ]
    );
}

/// What is reported of a method that failed like this, by a client that has reported nothing yet.
async fn report_of(method: &'static str, failure: Value) -> Value {
    let setup = Setup::new();
    let worker = setup.ready_worker().await;
    let answer = setup.ask_for(method, CallTimeout::Never).await;
    let mut failure = failure;
    failure["error"] = json!("failed");
    worker.fails(failure).await;
    assert!(matches!(answer.await.unwrap(), Err(CallError::Failed(_))));
    let mut reported = setup.reported();
    assert_eq!(reported.len(), 1, "{method}: {reported:?}");
    reported.remove(0)
}

fn cannot_open() -> Value {
    json!({ "errorName": "SqliteError", "errorCode": "SQLITE_CANTOPEN" })
}

#[tokio::test(start_paused = true)]
async fn a_pass_that_nobody_waits_for_and_the_machine_stopped_is_a_warning() {
    for method in [
        "index.session",
        "index.sweep",
        "index.commandTerminalConversation",
        "index.offTaskAgentTurns",
        "index.buildWhenQuiet",
        "archive.session",
        "archive.sweep",
        "transcripts.convertLegacy",
        "vec.migrateLayout",
        "embed.nextBatch",
        "embed.write",
        "summary.fingerprint",
        "summary.candidates",
        "summary.save",
        "graph.requestRegionNames",
    ] {
        let report = report_of(method, cannot_open()).await;
        assert_eq!(report["level"], "warning", "{method}");
        assert_eq!(
            report["fingerprint"],
            json!([
                "retrieval-call",
                method,
                "SqliteError",
                "SQLITE_CANTOPEN",
                "warning"
            ])
        );
    }
    for code in ["SQLITE_BUSY", "SQLITE_FULL", "SQLITE_CANTOPEN_ISDIR"] {
        let stopped = json!({ "errorName": "SqliteError", "errorCode": code });
        let report = report_of("index.session", stopped).await;
        assert_eq!(report["level"], "warning", "{code}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_call_that_somebody_waits_for_stays_an_error() {
    for method in [
        "search.conversations",
        "search.commits",
        "search.commandTerminalConversations",
        "related.rank",
        "answer.prepare",
        "graph.snapshot",
        "graph.refresh",
        "transcript.page",
        "transcript.task",
        "usage.read",
        "task.knowledge",
        "summary.forTask",
        "sessions.summaries",
        "projects.summaries",
        "status.indexAll",
        "index.rebuild",
        "index.rebuildPlan",
        "project.close",
    ] {
        let report = report_of(method, cannot_open()).await;
        assert_eq!(report["level"], "error", "{method}");
        assert_eq!(
            report["fingerprint"],
            json!(["retrieval-call", method, "SqliteError", "SQLITE_CANTOPEN"])
        );
    }
}

/// Ours to mend, whoever waits.
#[tokio::test(start_paused = true)]
async fn a_mistake_of_the_code_in_the_background_stays_an_error() {
    for failure in [
        json!({ "errorName": "TypeError" }),
        json!({ "errorName": "SqliteError", "errorCode": "SQLITE_ERROR" }),
        json!({ "errorName": "SqliteError", "errorCode": "SQLITE_CONSTRAINT_UNIQUE" }),
        json!({ "errorName": "SqliteError", "errorCode": "SQLITE_MISUSE" }),
    ] {
        let report = report_of("index.session", failure).await;
        assert_eq!(report["level"], "error", "{report}");
        assert_eq!(report["fingerprint"].as_array().unwrap().len(), 4);
    }
}

#[tokio::test(start_paused = true)]
async fn a_database_that_would_not_open_says_whether_its_file_was_there() {
    for (told, expected) in [
        (json!(true), json!("yes")),
        (json!(false), json!("no")),
        (Value::Null, Value::Null),
        // Only yes or no is passed on.
        (json!(r"C:\Users\dev\project.db"), Value::Null),
    ] {
        let mut failure = cannot_open();
        failure["dbFileExists"] = told;
        let report = report_of("index.session", failure).await;
        assert_eq!(report["tags"]["db_file_exists"], expected);
        assert!(!report.to_string().contains("Users"), "{report}");
        // The file does not split the group.
        assert_eq!(report["fingerprint"].as_array().unwrap().len(), 5);
    }
}

/// A worker that starts again loads the library again.
#[tokio::test(start_paused = true)]
async fn a_late_load_that_worked_does_not_silence_one_that_did_not() {
    let setup = Setup::new();
    let worker = setup.ready_worker().await;
    for late_load in [
        Some("loaded"),
        Some("loaded"),
        None,
        Some("bad_image"),
        Some("loaded"),
    ] {
        let mut failed = json!({
            "type": "handledError", "code": "sqlite_vec_load",
            "errorName": "Error", "errorCode": "ERR_DLOPEN_FAILED",
        });
        if let Some(late_load) = late_load {
            failed["lateLoad"] = json!(late_load);
        }
        worker.says(failed).await;
    }
    // Another code with the same word is none that the worker got over.
    worker
        .says(json!({ "type": "handledError", "code": "index_failed", "lateLoad": "loaded" }))
        .await;
    let sent: Vec<(Value, Value)> = setup
        .reported()
        .into_iter()
        .map(|mut report| (report["level"].take(), report["fingerprint"].take()))
        .collect();
    let load = ["retrieval-worker", "sqlite_vec_load", "ERR_DLOPEN_FAILED"];
    assert_eq!(
        sent,
        [
            (
                json!("warning"),
                json!([load[0], load[1], load[2], "warning"])
            ),
            (json!("error"), json!(load)),
            (json!("error"), json!([load[0], "index_failed", "none"])),
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn reports_what_the_worker_relays_once_for_each_code() {
    let setup = Setup::new();
    let worker = setup.ready_worker().await;
    for relayed in [
        json!({ "code": "index_failed_a", "errorName": "SqliteError", "errorCode": "SQLITE_FULL" }),
        json!({ "code": "index_failed_a", "errorName": "SqliteError", "errorCode": "SQLITE_FULL" }),
        json!({ "code": "index_failed_b", "errorName": "RangeError" }),
        json!({ "code": "index_failed_c" }),
    ] {
        let mut message = relayed;
        message["type"] = json!("handledError");
        worker.says(message).await;
    }
    let fingerprints: Vec<Value> = setup
        .reported()
        .iter()
        .map(|report| report["fingerprint"].clone())
        .collect();
    assert_eq!(
        fingerprints,
        [
            json!(["retrieval-worker", "index_failed_a", "SQLITE_FULL"]),
            json!(["retrieval-worker", "index_failed_b", "RangeError"]),
            json!(["retrieval-worker", "index_failed_c", "none"]),
        ]
    );
    assert_eq!(
        setup.reported()[0]["tags"],
        json!({ "code": "index_failed_a", "source": "retrieval_worker", "error_name": "SqliteError", "errno": "SQLITE_FULL" })
    );
    assert_eq!(setup.app.noted.lock().unwrap().len(), 0);

    // This one is noted each time, and reported once.
    for _ in 0..2 {
        let failed =
            json!({ "type": "handledError", "code": "app_nap_begin", "errorName": "TypeError" });
        worker.says(failed).await;
    }
    assert_eq!(*setup.app.noted.lock().unwrap(), ["app nap failed"; 2]);
    assert_eq!(setup.reported().len(), 4);
}

#[tokio::test(start_paused = true)]
async fn says_in_fixed_words_why_the_extension_did_not_load() {
    let secret = r"secret detail at C:\Users\dev\vec0.dll";
    for (relayed, first_run, expected) in [
        (
            json!({ "loadCause": "not_found", "fileExists": true }),
            "unknown",
            json!({ "load_cause": "not_found", "vec_file_exists": "yes" }),
        ),
        (
            json!({ "loadCause": "not_found", "fileExists": false, "dirExists": false }),
            "yes",
            json!({ "load_cause": "not_found", "vec_file_exists": "no", "vec_dir_exists": "no" }),
        ),
        (
            json!({ "loadCause": "not_found", "fileExists": false, "dirExists": true }),
            "no",
            json!({ "load_cause": "not_found", "vec_file_exists": "no", "vec_dir_exists": "yes" }),
        ),
        (json!({}), "unknown", json!({})),
        (
            json!({ "unpackedMissing": "0", "fileAppeared": false }),
            "unknown",
            json!({ "unpacked_missing": "0", "vec_file_appeared": "no" }),
        ),
        (
            json!({ "unpackedMissing": ">=5", "fileAppeared": true, "lateLoad": "loaded" }),
            "unknown",
            json!({ "unpacked_missing": ">=5", "vec_file_appeared": "yes", "vec_late_load": "loaded" }),
        ),
        (
            json!({ "fileAppeared": true, "lateLoad": "bad_image" }),
            "unknown",
            json!({ "vec_file_appeared": "yes", "vec_late_load": "bad_image" }),
        ),
        (
            json!({ "loadCause": secret, "lateLoad": secret }),
            "unknown",
            json!({ "load_cause": "other", "vec_late_load": "other" }),
        ),
        (
            json!({ "unpackedMissing": secret, "fileAppeared": secret }),
            "unknown",
            json!({}),
        ),
    ] {
        let setup = Setup::new();
        *setup.app.first_run.lock().unwrap() = match first_run {
            "yes" => FirstRunAfterUpdate::Yes,
            "no" => FirstRunAfterUpdate::No,
            _ => FirstRunAfterUpdate::Unknown,
        };
        let worker = setup.ready_worker().await;
        let mut message = json!({ "type": "handledError", "code": "sqlite_vec_load",
                                  "errorName": "Error", "errorCode": "ERR_DLOPEN_FAILED" });
        for (name, value) in relayed.as_object().unwrap() {
            message[name] = value.clone();
        }
        worker.says(message).await;
        let mut tags = json!({
            "code": "sqlite_vec_load", "first_run_after_update": first_run,
            "source": "retrieval_worker", "error_name": "Error", "errno": "ERR_DLOPEN_FAILED",
        });
        for (name, value) in expected.as_object().unwrap() {
            tags[name] = value.clone();
        }
        let reported = setup.reported();
        assert_eq!(reported.len(), 1);
        assert_eq!(reported[0]["tags"], tags);
        let (level, last) = if expected["vec_late_load"] == "loaded" {
            ("warning", Some("warning"))
        } else {
            ("error", None)
        };
        let fingerprint: Vec<&str> = ["retrieval-worker", "sqlite_vec_load", "ERR_DLOPEN_FAILED"]
            .into_iter()
            .chain(last)
            .collect();
        assert_eq!(reported[0]["fingerprint"], json!(fingerprint));
        assert_eq!(reported[0]["level"], level);
        assert!(!reported[0].to_string().contains("secret"));
    }
}

#[tokio::test(start_paused = true)]
async fn asks_the_worker_to_check_app_nap() {
    let setup = Setup::new();
    let check = || {
        let check = setup.client.check_app_nap(Duration::from_secs(5));
        tokio::spawn(check)
    };
    let passed = check();
    settle().await;
    let worker = setup.worker();
    worker.is_ready().await;
    assert_eq!(worker.sent("request")[0]["method"], "appNap.selfCheck");
    worker
        .answers(json!({ "outcome": "passed", "errorName": null }))
        .await;
    let result = serde_json::to_value(passed.await.unwrap().unwrap()).unwrap();
    assert_eq!(result, json!({ "outcome": "passed", "errorName": null }));

    let failed = check();
    settle().await;
    worker
        .fails(json!({ "error": "boom", "errorName": "TypeError" }))
        .await;
    assert_eq!(
        failed.await.unwrap().unwrap_err().name.as_deref(),
        Some("TypeError")
    );

    let left = check();
    settle().await;
    worker.exits(1).await;
    assert_eq!(left.await.unwrap().unwrap(), None);
}

#[tokio::test(start_paused = true)]
async fn leaves_a_worker_alone_that_copies_the_write_ahead_log() {
    for step in ["db:checkpoint-tick", "db:checkpoint-after-write"] {
        let setup = Setup::new();
        let worker = setup.ready_worker().await;
        // Six wait at once, and none of them is counted against it.
        let mut answers = Vec::new();
        for _ in 0..6 {
            answers.push(setup.ask().await);
        }
        worker.is_held_in(step).await;
        advance(INTERACTIVE_TIMEOUT).await;
        for answer in answers {
            assert_eq!(
                refusal(answer).await,
                "The retrieval worker is checkpointing"
            );
        }
        assert_eq!((worker.kills(), setup.has_crashed()), (0, false));
        // The next call goes to the same worker.
        let next = setup.ask().await;
        worker.answers(json!([])).await;
        assert_eq!(next.await.unwrap(), Ok(json!([])));
        assert_eq!(setup.started(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn ends_a_worker_that_copies_for_too_long() {
    let setup = Setup::new();
    let worker = setup.ready_worker().await;
    worker.is_held_in("db:checkpoint-tick").await;
    // The first timeout starts the time it has.
    for _ in 0..CHECKPOINT_HOLD_MAX.as_secs() / INTERACTIVE_TIMEOUT.as_secs() {
        let answer = setup.ask().await;
        advance(INTERACTIVE_TIMEOUT).await;
        assert_eq!(
            refusal(answer).await,
            "The retrieval worker is checkpointing"
        );
    }
    assert_eq!(worker.kills(), 0);
    let last = setup.ask().await;
    advance(INTERACTIVE_TIMEOUT).await;
    assert_eq!(refusal(last).await, NOT_IN_TIME);
    assert_eq!(worker.kills(), 1);
    assert!(setup.crashes()[0].starts_with("request_timeout"));
}

#[tokio::test(start_paused = true)]
async fn starts_the_time_of_each_copy_anew() {
    let setup = Setup::new();
    let worker = setup.ready_worker().await;
    for _ in 0..2 {
        worker.is_held_in("db:checkpoint-tick").await;
        let answer = setup.ask().await;
        advance(INTERACTIVE_TIMEOUT).await;
        assert_eq!(
            refusal(answer).await,
            "The retrieval worker is checkpointing"
        );
        // It said something, so that copy is over.
        worker
            .says(json!({ "type": "event", "event": "graph-changed", "projectId": "project-1" }))
            .await;
        advance(CHECKPOINT_HOLD_MAX + Duration::from_millis(1)).await;
    }
    assert_eq!(worker.kills(), 0);
}

#[tokio::test(start_paused = true)]
async fn ends_a_worker_held_in_anything_else() {
    // In other work, or in a copy that was over before the call.
    for (step, then_logs) in [
        ("transcript:parse-codex", false),
        ("db:checkpoint-tick", true),
    ] {
        let setup = Setup::new();
        let worker = setup.ready_worker().await;
        worker.is_held_in(step).await;
        if then_logs {
            worker
                .says(json!({ "type": "log", "level": "log", "text": "answering again" }))
                .await;
        }
        let answer = setup.ask().await;
        advance(INTERACTIVE_TIMEOUT).await;
        assert_eq!(refusal(answer).await, NOT_IN_TIME);
        assert_eq!(worker.kills(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn ends_a_worker_that_does_not_answer_and_says_what_waited() {
    let setup = Setup::with_policy(5, vec![1_000, 5_000, 15_000]);
    let background = setup
        .ask_for("summary.candidates", CallTimeout::Never)
        .await;
    let interactive = setup.ask().await;
    let worker = setup.worker();
    worker.is_ready().await;
    advance(INTERACTIVE_TIMEOUT - Duration::from_millis(1)).await;
    assert_eq!(worker.kills(), 0);
    advance(Duration::from_millis(1)).await;
    assert_eq!(refusal(interactive).await, NOT_IN_TIME);
    assert_eq!(refusal(background).await, NOT_IN_TIME);
    assert_eq!((worker.kills(), worker.sent("shutdown").len()), (1, 1));
    assert_eq!(
        setup.client.unavailable_reason().unwrap(),
        "The retrieval worker stopped (did not answer projects.summaries in time)"
    );
    // Its exit is no second crash.
    worker.exits(1).await;
    assert_eq!(
        setup.crashes(),
        [
            "request_timeout method=projects.summaries pending=summary.candidates request_timer_late=on_time worker_gap=no app_nap=unreported"
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn gives_the_background_all_the_time_it_needs() {
    let setup = Setup::new();
    let answer = setup.ask_patiently().await;
    setup.worker().is_ready().await;
    advance(INTERACTIVE_TIMEOUT * 10).await;
    assert_eq!(setup.worker().kills(), 0);
    setup.worker().answers(json!([])).await;
    assert_eq!(answer.await.unwrap(), Ok(json!([])));
}

#[tokio::test(start_paused = true)]
async fn fails_what_waits_when_the_worker_exits_and_tells_of_the_next() {
    let setup = Setup::new();
    let events = setup.events();
    let first = setup.ask().await;
    let first_worker = setup.worker();
    first_worker.is_ready().await;
    assert_eq!(*events.lock().unwrap(), ["ready"]);
    first_worker.exits(3).await;
    assert_eq!(refusal(first).await, "The retrieval worker exited");

    // One that never was ready was never there.
    let second = setup.ask().await;
    setup.worker().exits(1).await;
    assert_eq!(
        refusal(second).await,
        "The retrieval worker exited before it was ready"
    );

    let third = setup.ask().await;
    setup.worker().is_ready().await;
    setup.worker().answers(json!([])).await;
    assert_eq!(third.await.unwrap(), Ok(json!([])));
    setup.client.dispose();
    assert_eq!(
        *events.lock().unwrap(),
        ["ready", "down", "ready", "respawned", "down"]
    );
    assert_eq!(setup.started(), 3);
    assert_eq!(
        setup.crashes(),
        [
            "exit code=3 app_nap=unreported",
            "exit code=1 app_nap=unreported"
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn tells_of_the_first_that_is_ready_after_any_failed_start() {
    // It could not be started, or it was not ready in time.
    let setup = Setup::new();
    *setup.launcher.failures.lock().unwrap() = 1;
    let events = setup.events();
    let refused = setup.ask().await;
    // With no wait after a crash another could start at once, so nothing says why.
    assert_eq!(
        refusal(refused).await,
        "The retrieval worker is unavailable"
    );
    assert_eq!(setup.started(), 0);
    let (late, silent) = setup.silent_worker().await;
    advance(READY_TIMEOUT).await;
    assert_eq!(refusal(late).await, NOT_STARTED);
    assert_eq!((silent.kills(), silent.sent("shutdown").len()), (1, 1));
    assert!(events.lock().unwrap().is_empty());

    setup.ready_worker().await;
    assert_eq!(*events.lock().unwrap(), ["ready", "respawned"]);
    // The late one ends when it ends.
    silent.exits(1).await;
    assert_eq!(
        setup.crashes(),
        [
            "fork_failed",
            "ready_timeout spawned=yes ready_timer_late=on_time worker_gap=no app_nap=unreported"
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn gives_up_after_three_starts_that_failed() {
    let options = retrieval_policy_options();
    assert_eq!(options.service, "kangentic-retrieval");
    let setup = Setup::with_policy(options.max_crashes, vec![0]);
    *setup.launcher.failures.lock().unwrap() = 3;
    for _ in 0..3 {
        assert!(!setup.policy.exhausted());
        refusal(setup.ask().await).await;
    }
    assert!(setup.policy.exhausted());
    let refused = refusal(setup.ask().await).await;
    assert_eq!(refused, "The retrieval worker stopped (failed to start)");
    assert_eq!(setup.started(), 0);
}

#[tokio::test(start_paused = true)]
async fn gives_up_after_too_many_crashes_and_says_why() {
    let setup = Setup::with_policy(2, vec![0]);
    for _ in 0..2 {
        let answer = setup.ask().await;
        setup.worker().exits(1).await;
        refusal(answer).await;
    }
    let refused = refusal(setup.ask().await).await;
    assert_eq!(refused, "The retrieval worker stopped (exited with code 1)");
    assert_eq!(setup.client.unavailable_reason(), Some(refused));
    assert_eq!(setup.started(), 2);

    // Before that, it waits a moment.
    let setup = Setup::with_policy(3, vec![1_000]);
    assert_eq!(setup.client.unavailable_reason(), None);
    *setup.launcher.failures.lock().unwrap() = 1;
    assert_eq!(
        refusal(setup.ask().await).await,
        "The retrieval worker stopped (failed to start)"
    );
}

#[tokio::test(start_paused = true)]
async fn does_not_mind_the_exit_of_a_worker_it_replaced() {
    let setup = Setup::new();
    let first = setup.ask().await;
    let first_worker = setup.worker();
    first_worker.is_ready().await;
    advance(INTERACTIVE_TIMEOUT).await;
    refusal(first).await;
    let second = setup.ask().await;
    assert_eq!(setup.started(), 2);
    first_worker.exits(1).await;
    setup.worker().is_ready().await;
    setup.worker().answers(json!([])).await;
    assert_eq!(second.await.unwrap(), Ok(json!([])));
}

#[tokio::test(start_paused = true)]
async fn passes_on_what_the_worker_tells() {
    let setup = Setup::new();
    let events: Arc<Mutex<Vec<RetrievalEvent>>> = Arc::default();
    let heard = Arc::clone(&events);
    setup.client.listen(Arc::new(move |event| {
        heard.lock().unwrap().push(event.clone())
    }));
    let worker = setup.ready_worker().await;
    let progress = json!({ "pass": 7, "stage": "reading", "percent": 41 });
    for message in [
        json!({ "type": "event", "event": "graph-changed", "projectId": "project-1" }),
        json!({ "type": "event", "event": "graph-progress", "projectId": "project-1", "progress": progress }),
        json!({ "type": "event", "event": "graph-progress", "projectId": "project-1" }),
        json!({ "type": "slow-span", "label": "db:checkpoint", "ms": 21.5 }),
        json!({ "type": "write-hold", "heldMs": 9_400 }),
        json!({ "type": "log", "level": "warn", "text": "map rebuilt" }),
    ] {
        worker.says(message).await;
    }
    let project_id = "project-1".to_owned();
    assert_eq!(
        *events.lock().unwrap(),
        [
            RetrievalEvent::Ready,
            RetrievalEvent::GraphChanged {
                project_id: project_id.clone()
            },
            RetrievalEvent::GraphProgress {
                project_id,
                progress: serde_json::from_value(progress).unwrap()
            },
        ]
    );
    assert_eq!(
        *setup.app.noted.lock().unwrap(),
        ["worker:db:checkpoint took 21.5", "held for 9400"]
    );
}

#[test]
fn tells_only_of_a_long_hold() {
    assert_eq!(write_hold_message_for(999.9), None);
    let told = serde_json::to_value(write_hold_message_for(1_000.4)).unwrap();
    assert_eq!(told, json!({ "type": "write-hold", "heldMs": 1000.0 }));
}

#[tokio::test(start_paused = true)]
async fn closes_a_project_only_in_a_worker_that_runs() {
    let setup = Setup::new();
    setup.client.close_project("project-1").await;
    setup.client.notify_running(METHOD, json!({}));
    assert_eq!(setup.started(), 0);

    let worker = setup.ready_worker().await;
    let closing = |setup: &Setup| {
        let client = setup.client.clone();
        tokio::spawn(async move { client.close_project("project-1").await })
    };
    let closed = closing(&setup);
    settle().await;
    let request = worker.sent("request").pop().unwrap();
    assert_eq!(request["method"], "project.close");
    assert_eq!(request["params"], json!({ "projectId": "project-1" }));
    // `undefined` is not in the message at all.
    worker
        .says(json!({ "type": "reply", "id": request["id"], "ok": true }))
        .await;
    assert!(closed.is_finished());
    assert_eq!(worker.kills(), 0);

    // One that does not is ended, and waited for.
    let closed = closing(&setup);
    advance(Duration::from_secs(3)).await;
    assert_eq!((worker.kills(), closed.is_finished()), (1, false));
    worker.exits(1).await;
    assert!(closed.is_finished());

    // So is one that says it could not.
    let worker = setup.ready_worker().await;
    let closed = closing(&setup);
    settle().await;
    worker.fails(json!({ "error": "database is locked" })).await;
    assert_eq!((worker.kills(), closed.is_finished()), (1, false));
    worker.exits(0).await;
    assert!(closed.is_finished());

    // One that exits meanwhile holds nothing any more.
    let worker = setup.ready_worker().await;
    let closed = closing(&setup);
    settle().await;
    worker.exits(1).await;
    assert!(closed.is_finished());
    assert_eq!(worker.kills(), 0);
    // The one that did not close it is a crash like any call without an answer.
    let crashes = setup.crashes();
    assert!(
        crashes[0].starts_with("request_timeout method=project.close pending=projects.summaries")
    );
    assert_eq!(crashes[1], "exit code=1 app_nap=unreported");
}

#[tokio::test(start_paused = true)]
async fn tells_each_worker_whether_app_nap_is_held() {
    let setup = Setup::new();
    setup.client.set_app_nap_held(true);
    assert_eq!(setup.started(), 0);
    let answer = setup.ask().await;
    let worker = setup.worker();
    assert_eq!(worker.sent("init")[0]["appNapHeld"], true);
    for held in [false, false, true] {
        setup.client.set_app_nap_held(held);
    }
    let held: Vec<Value> = worker
        .sent("appNapHeld")
        .iter()
        .map(|message| message["held"].clone())
        .collect();
    assert_eq!(held, [json!(false), json!(true)]);

    // What the worker says of itself goes into the report of its crash.
    worker.is_ready().await;
    worker
        .says(json!({ "type": "appNapState", "state": "held" }))
        .await;
    worker
        .says(json!({ "type": "appNapState", "state": "/private/path" }))
        .await;
    advance(INTERACTIVE_TIMEOUT).await;
    refusal(answer).await;
    setup.ask().await;
    setup.worker().exits(1).await;
    let crashes = setup.crashes();
    assert!(crashes[0].ends_with("app_nap=held"));
    assert_eq!(crashes[1], "exit code=1 app_nap=unreported");
}

#[tokio::test(start_paused = true)]
async fn gives_a_call_its_time_again_when_the_app_was_held_up() {
    // Late once, and then on time.
    let setup = Setup::new();
    let worker = setup.ready_worker().await;
    let answer = setup.ask().await;
    setup.is_held(21_000);
    advance(INTERACTIVE_TIMEOUT).await;
    assert_eq!((worker.kills(), setup.has_crashed()), (0, false));
    advance(INTERACTIVE_TIMEOUT).await;
    assert_eq!(refusal(answer).await, NOT_IN_TIME);
    assert!(setup.crashes()[0].contains("request_timer_late=5-30s"));

    // Late twice: there is no third time, and the longer one counts.
    let setup = Setup::new();
    let worker = setup.ready_worker().await;
    let answer = setup.ask().await;
    setup.is_held(6_000);
    advance(INTERACTIVE_TIMEOUT).await;
    assert!(!setup.has_crashed());
    setup.is_held(31_000);
    advance(INTERACTIVE_TIMEOUT).await;
    assert_eq!(worker.kills(), 1);
    refusal(answer).await;
    assert!(setup.crashes()[0].contains("request_timer_late=30s+"));

    // The answer comes in the second time.
    let setup = Setup::new();
    let worker = setup.ready_worker().await;
    let answer = setup.ask().await;
    setup.is_held(21_000);
    advance(INTERACTIVE_TIMEOUT).await;
    worker.answers(json!([])).await;
    assert_eq!(answer.await.unwrap(), Ok(json!([])));
    advance(INTERACTIVE_TIMEOUT).await;
    assert_eq!((worker.kills(), setup.has_crashed()), (0, false));
}

#[tokio::test(start_paused = true)]
async fn gives_a_start_its_time_again_when_the_app_was_held_up() {
    let setup = Setup::new();
    let (answer, worker) = setup.silent_worker().await;
    setup.is_held(36_000);
    advance(READY_TIMEOUT).await;
    assert_eq!((worker.kills(), setup.has_crashed()), (0, false));
    worker.is_ready().await;
    worker.answers(json!([])).await;
    assert_eq!(answer.await.unwrap(), Ok(json!([])));
    // Nothing is left that could end it.
    advance(READY_TIMEOUT * 10).await;
    assert_eq!((worker.kills(), setup.has_crashed()), (0, false));

    // Only once, and the longer delay counts.
    for (holds, late) in [
        ([36_000, 0], "30s+"),
        ([30_000, 10_000], "30s+"),
        ([5_001, 0], "5-30s"),
    ] {
        let setup = Setup::new();
        let (answer, worker) = setup.silent_worker().await;
        for ms in holds {
            assert_eq!(worker.kills(), 0);
            setup.is_held(ms);
            advance(READY_TIMEOUT).await;
        }
        assert_eq!(refusal(answer).await, NOT_STARTED);
        assert_eq!(worker.kills(), 1);
        assert_eq!(
            setup.crashes(),
            [format!(
                "ready_timeout spawned=yes ready_timer_late={late} worker_gap=no app_nap=unreported"
            )]
        );
    }

    // Five seconds are not enough for that.
    for ms in [4_000, 5_000] {
        let setup = Setup::new();
        let (_, worker) = setup.silent_worker().await;
        setup.is_held(ms);
        advance(READY_TIMEOUT).await;
        assert_eq!(worker.kills(), 1);
        assert!(setup.crashes()[0].contains("ready_timer_late=1-5s"));
    }
}

#[tokio::test(start_paused = true)]
async fn hears_a_worker_that_is_ready_at_the_last_moment() {
    let setup = Setup::new();
    let (answer, worker) = setup.silent_worker().await;
    tokio::time::advance(READY_TIMEOUT).await;
    let ready = serde_json::from_value(json!({ "type": "ready" })).unwrap();
    worker
        .events
        .send(RetrievalWorkerEvent::Message(ready))
        .unwrap();
    settle().await;
    assert_eq!((worker.kills(), setup.has_crashed()), (0, false));
    worker.answers(json!([])).await;
    assert_eq!(answer.await.unwrap(), Ok(json!([])));
}

#[tokio::test(start_paused = true)]
async fn gives_a_start_its_time_again_when_the_system_did_not_run_the_worker() {
    // Then it is ready.
    let setup = Setup::new();
    let (answer, worker) = setup.silent_worker().await;
    worker.was_not_scheduled().await;
    advance(READY_TIMEOUT).await;
    assert_eq!((worker.kills(), setup.has_crashed()), (0, false));
    worker.is_ready().await;
    worker.answers(json!([])).await;
    assert_eq!(answer.await.unwrap(), Ok(json!([])));

    // Once for that and once for the app, which are three times in all.
    for (held_ms, late) in [(0, "on_time"), (30_000, "30s+")] {
        let setup = Setup::new();
        let (answer, worker) = setup.silent_worker().await;
        if held_ms > 0 {
            setup.is_held(held_ms);
            advance(READY_TIMEOUT).await;
        }
        for _ in 0..2 {
            assert_eq!(worker.kills(), 0);
            worker.was_not_scheduled().await;
            advance(READY_TIMEOUT).await;
        }
        assert_eq!(refusal(answer).await, NOT_STARTED);
        let crash = setup.crashes().remove(0);
        assert_eq!(
            crash,
            format!(
                "ready_timeout spawned=yes ready_timer_late={late} worker_gap=yes app_nap=unreported"
            )
        );
    }
}

/// How a silent worker comes after another.
#[derive(Clone, Copy)]
struct AfterGap {
    /// The first worker wrote that the system did not run it.
    first_wrote: bool,
    may_be_descheduled: bool,
}

const IN_THE_BACKGROUND: AfterGap = AfterGap {
    first_wrote: true,
    may_be_descheduled: true,
};

impl AfterGap {
    async fn start(self) -> (Setup, Answer, Arc<FakeWorker>) {
        let setup = Setup::new();
        setup
            .app
            .may_be_descheduled
            .store(self.may_be_descheduled, Ordering::Relaxed);
        let first = setup.ready_worker().await;
        if self.first_wrote {
            first.was_not_scheduled().await;
        }
        first.exits(1).await;
        let (answer, worker) = setup.silent_worker().await;
        assert_eq!(setup.started(), 2);
        (setup, answer, worker)
    }
}

/// The app comes to the front, or goes to the back.
fn is_in_front(setup: &Setup, in_front: bool) {
    setup
        .app
        .may_be_descheduled
        .store(!in_front, Ordering::Relaxed);
}

#[tokio::test(start_paused = true)]
async fn waits_for_a_silent_worker_as_long_as_the_app_is_in_the_background() {
    let (setup, answer, worker) = IN_THE_BACKGROUND.start().await;
    for _ in 0..3 {
        advance(READY_TIMEOUT).await;
    }
    assert_eq!(worker.kills(), 0);
    worker.is_ready().await;
    worker.answers(json!([])).await;
    assert_eq!(answer.await.unwrap(), Ok(json!([])));
    assert_eq!(setup.crashes().len(), 1);

    // In front it has one whole time more, each time the app comes back.
    for in_front in [
        vec![false, false, true, true],
        vec![false, true, false, true, true],
    ] {
        let (setup, answer, worker) = IN_THE_BACKGROUND.start().await;
        for in_front in in_front {
            assert_eq!(worker.kills(), 0);
            is_in_front(&setup, in_front);
            advance(READY_TIMEOUT).await;
        }
        assert_eq!(worker.kills(), 1);
        assert_eq!(refusal(answer).await, NOT_STARTED);
        assert_eq!(
            setup.crashes()[1],
            "ready_timeout spawned=yes ready_timer_late=on_time worker_gap=no app_nap=unreported"
        );
    }

    // What it wrote itself gives it no second one.
    let start = AfterGap {
        first_wrote: false,
        ..IN_THE_BACKGROUND
    };
    let (setup, _, worker) = start.start().await;
    worker.was_not_scheduled().await;
    for in_front in [false, false, false, true, true] {
        assert_eq!(worker.kills(), 0);
        is_in_front(&setup, in_front);
        advance(READY_TIMEOUT).await;
    }
    assert_eq!(worker.kills(), 1);
}

#[tokio::test(start_paused = true)]
async fn counts_a_silent_worker_that_nothing_excuses() {
    for start in [
        AfterGap {
            may_be_descheduled: false,
            ..IN_THE_BACKGROUND
        },
        AfterGap {
            first_wrote: false,
            ..IN_THE_BACKGROUND
        },
    ] {
        let (_, answer, worker) = start.start().await;
        advance(READY_TIMEOUT).await;
        assert_eq!(worker.kills(), 1);
        assert_eq!(refusal(answer).await, NOT_STARTED);
    }
}

#[tokio::test(start_paused = true)]
async fn remembers_the_gap_until_a_worker_is_ready() {
    // The first wrote it and was ended, and the second went without a word and without a crash.
    let setup = Setup::new();
    let (_, first) = setup.silent_worker().await;
    first.was_not_scheduled().await;
    advance(READY_TIMEOUT).await;
    advance(READY_TIMEOUT).await;
    assert_eq!(first.kills(), 1);
    let (_, second) = setup.silent_worker().await;
    let client = setup.client.clone();
    let closing = tokio::spawn(async move { client.close_project("project-1").await });
    advance(Duration::from_secs(3)).await;
    assert_eq!(second.kills(), 1);
    advance(Duration::from_secs(3)).await;
    assert!(closing.is_finished());
    is_in_front(&setup, false);
    let (_, third) = setup.silent_worker().await;
    for _ in 0..3 {
        advance(READY_TIMEOUT).await;
    }
    assert_eq!(third.kills(), 0);
    assert_eq!(setup.crashes().len(), 1);

    // Here the second was ready.
    let setup = Setup::new();
    is_in_front(&setup, false);
    let (_, first) = setup.silent_worker().await;
    first.was_not_scheduled().await;
    first.exits(1).await;
    setup.ready_worker().await.exits(1).await;
    let (_, third) = setup.silent_worker().await;
    advance(READY_TIMEOUT).await;
    assert_eq!(third.kills(), 1);
}

#[tokio::test(start_paused = true)]
async fn fails_a_call_in_its_own_time_and_leaves_the_worker_to_start() {
    let (setup, _, worker) = IN_THE_BACKGROUND.start().await;
    let waiting = setup.ask().await;
    advance(INTERACTIVE_TIMEOUT).await;
    assert_eq!(
        refusal(waiting).await,
        "The retrieval worker has not started"
    );
    assert_eq!((worker.kills(), worker.sent("shutdown").len()), (0, 0));
    // Only the call of the background is left to send.
    worker.is_ready().await;
    assert_eq!(worker.sent("request").len(), 1);
    let next = setup.ask().await;
    worker.answers(json!("tail")).await;
    assert_eq!(next.await.unwrap(), Ok(json!("tail")));

    let (setup, _, worker) = IN_THE_BACKGROUND.start().await;
    let waiting = setup.ask().await;
    worker.exits(1).await;
    assert_eq!(
        refusal(waiting).await,
        "The retrieval worker exited before it was ready"
    );
}

#[tokio::test(start_paused = true)]
async fn gives_a_call_its_time_again_when_the_system_did_not_run_the_worker() {
    let setup = Setup::new();
    let worker = setup.ready_worker().await;
    let answer = setup.ask().await;
    worker.was_not_scheduled().await;
    advance(INTERACTIVE_TIMEOUT).await;
    assert_eq!((worker.kills(), setup.has_crashed()), (0, false));
    worker.answers(json!("tail")).await;
    assert_eq!(answer.await.unwrap(), Ok(json!("tail")));

    // Once for that and once for the app.
    for (held_ms, late) in [(0, "on_time"), (10_000, "5-30s")] {
        let setup = Setup::new();
        let worker = setup.ready_worker().await;
        let answer = setup.ask().await;
        if held_ms > 0 {
            setup.is_held(held_ms);
            advance(INTERACTIVE_TIMEOUT).await;
        }
        for _ in 0..2 {
            assert_eq!(worker.kills(), 0);
            worker.was_not_scheduled().await;
            advance(INTERACTIVE_TIMEOUT).await;
        }
        assert_eq!(refusal(answer).await, NOT_IN_TIME);
        let crash = setup.crashes().remove(0);
        assert!(crash.contains(&format!("request_timer_late={late} worker_gap=yes")));
    }

    // What it wrote before the call says nothing of it.
    let setup = Setup::new();
    let worker = setup.ready_worker().await;
    worker.was_not_scheduled().await;
    setup.ask().await;
    advance(INTERACTIVE_TIMEOUT).await;
    assert_eq!(worker.kills(), 1);
    assert!(setup.crashes()[0].contains("worker_gap=no"));
}

/// A worker that holds its activity, in the background, with other calls under way, and one call that gets no
/// answer: the app's timer is late first, and the worker says that it was not run.
async fn worker_that_is_behind(probe: Option<WriteLockProbe>) -> (Setup, Arc<FakeWorker>, Answer) {
    let setup = Setup::new();
    let worker = setup.ready_worker().await;
    worker
        .says(json!({ "type": "appNapState", "state": "held" }))
        .await;
    setup.app.is_unfocused.store(true, Ordering::Relaxed);
    setup.client.set_write_lock_probe(probe);
    let answer = setup.ask().await;
    setup.is_held(8_000);
    advance(INTERACTIVE_TIMEOUT).await;
    worker.was_not_scheduled().await;
    worker.is_held_in("method:summary.fingerprint").await;
    (setup, worker, answer)
}

#[tokio::test(start_paused = true)]
async fn leaves_a_worker_alone_that_is_only_behind() {
    let (setup, worker, answer) = worker_that_is_behind(Some(Arc::new(|| Ok(false)))).await;
    advance(INTERACTIVE_TIMEOUT).await;
    assert_eq!(refusal(answer).await, "The retrieval worker is behind");
    let second = setup.ask().await;
    advance(INTERACTIVE_TIMEOUT).await;
    assert_eq!(refusal(second).await, "The retrieval worker is behind");
    assert_eq!((worker.kills(), worker.sent("shutdown").len()), (0, 0));
    assert!(!setup.has_crashed());
}

#[tokio::test(start_paused = true)]
async fn ends_a_worker_that_may_hold_the_write_lock() {
    let held: WriteLockProbe = Arc::new(|| Ok(true));
    let fails: WriteLockProbe = Arc::new(|| {
        Err(Box::new(CaughtError {
            name: Some("TypeError".to_owned()),
            message: "The database connection is not open".to_owned(),
            ..CaughtError::default()
        }))
    });
    for (probe, reports) in [(None, 0), (Some(held), 0), (Some(fails), 1)] {
        let (setup, worker, answer) = worker_that_is_behind(probe).await;
        advance(INTERACTIVE_TIMEOUT).await;
        assert_eq!(worker.kills(), 0);
        advance(INTERACTIVE_TIMEOUT).await;
        assert_eq!(refusal(answer).await, NOT_IN_TIME);
        assert_eq!(worker.kills(), 1);
        let reported = setup.reported();
        assert_eq!(reported.len(), reports);
        for report in reported {
            assert_eq!(report["tags"]["source"], "retrieval_write_lock_probe");
            assert_eq!(report["tags"]["stage"], "call_timeout");
            assert_eq!(report["level"], "error");
        }
        assert!(
            setup.crashes()[0].contains("request_timer_late=5-30s worker_gap=yes app_nap=held"),
        );
    }

    // In front, or when the worker does not hold its activity, nobody asks.
    for (is_unfocused, state) in [(false, "held"), (true, "none")] {
        let setup = Setup::new();
        let worker = setup.ready_worker().await;
        worker
            .says(json!({ "type": "appNapState", "state": state }))
            .await;
        setup
            .app
            .is_unfocused
            .store(is_unfocused, Ordering::Relaxed);
        setup
            .client
            .set_write_lock_probe(Some(Arc::new(|| Ok(false))));
        setup.ask().await;
        advance(INTERACTIVE_TIMEOUT).await;
        assert_eq!(worker.kills(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn ends_for_good_without_waiting() {
    let setup = Setup::new();
    let answer = setup.ask().await;
    let worker = setup.worker();
    setup.client.dispose();
    assert_eq!((worker.kills(), worker.sent("shutdown").len()), (1, 1));
    let shut_down = "The retrieval worker was shut down";
    assert_eq!(refusal(answer).await, shut_down);
    assert_eq!(refusal(setup.ask().await).await, shut_down);
    worker.exits(0).await;
    assert_eq!((setup.started(), setup.has_crashed()), (1, false));
}

#[tokio::test(start_paused = true)]
async fn reports_every_crash_when_it_gives_up() {
    let setup = Setup::with_policy(3, vec![0]);
    let never_ready = setup.ask_patiently().await;
    advance(READY_TIMEOUT).await;
    refusal(never_ready).await;

    let exiting = setup.ready_worker().await;
    exiting
        .prints("Error: Cannot find module 'sqlite-vec'")
        .await;
    exiting.exits(3).await;

    for _ in 0..2 {
        setup
            .ask_for("summary.candidates", CallTimeout::Never)
            .await;
    }
    let interactive = setup.ask().await;
    let hung = setup.worker();
    hung.is_ready().await;
    hung.says(json!({ "type": "appNapState", "state": "held" }))
        .await;
    hung.prints("event loop held 31 s in index.rebuild").await;
    advance(INTERACTIVE_TIMEOUT).await;
    refusal(interactive).await;
    // The report waits for the last of what it printed.
    advance(Duration::from_secs(1)).await;

    let reports = setup.telemetry.reports.lock().unwrap();
    assert_eq!(reports.len(), 1);
    assert_eq!(
        reports[0].message,
        "test-retrieval worker exited repeatedly (exit code unknown)"
    );
    assert_eq!(
        json!(reports[0].tags),
        json!({ "source": "utility_process", "service": "test-retrieval", "exitCode": "unknown",
                "crashCount": "3", "cause": "request_timeout", "request_timer_late": "on_time" })
    );
    let context = &reports[0].contexts["utility_process"];
    assert_eq!(
        context["crashes"],
        json!([
            "ready_timeout spawned=no ready_timer_late=on_time worker_gap=no app_nap=unreported",
            "exit code=3 app_nap=unreported",
            "request_timeout method=projects.summaries pending=summary.candidates(2) request_timer_late=on_time worker_gap=no app_nap=held watchdog=\"event loop held 31 s in index.rebuild\"",
        ])
    );
    assert_eq!(
        context["stderrTail"],
        "event loop held 31 s in index.rebuild"
    );
    assert_eq!(context["appNapActivity"], "held");
    let tracked: Vec<Value> = setup.telemetry.tracked.lock().unwrap().clone();
    assert_eq!(
        tracked,
        [
            json!({ "service": "test-retrieval", "exitCode": -1, "cause": "ready_timeout", "phase": "first" }),
            json!({ "service": "test-retrieval", "exitCode": -1, "cause": "request_timeout", "phase": "latched" }),
        ]
    );
    assert_eq!(
        setup.client.unavailable_reason().unwrap(),
        "The retrieval worker stopped (did not answer projects.summaries in time: event loop held 31 s in index.rebuild)"
    );
}

#[tokio::test(start_paused = true)]
async fn says_whether_a_worker_runs() {
    let setup = Setup::new();
    assert!(!setup.client.is_running());
    setup.ask().await;
    assert!(setup.client.is_running());
    setup.client.dispose();
    assert!(!setup.client.is_running());
}

/// No crash has words here, so the reason says only that it restarts.
#[tokio::test(start_paused = true)]
async fn refuses_a_call_with_a_reason_when_no_crash_says_more() {
    let setup = Setup::with_policy(0, vec![0]);
    let restarting = "The retrieval worker is restarting";
    assert_eq!(refusal(setup.ask().await).await, restarting);
    assert_eq!(
        setup.client.unavailable_reason().as_deref(),
        Some(restarting)
    );
    assert_eq!(setup.started(), 0);
}

#[tokio::test(start_paused = true)]
async fn tells_every_listener_when_one_of_them_ends_the_worker() {
    let setup = Setup::new();
    let client = setup.client.clone();
    setup.client.listen(Arc::new(move |event| {
        if matches!(event, RetrievalEvent::Ready) {
            client.dispose();
        }
    }));
    let events = setup.events();
    setup.ask().await;
    setup.worker().is_ready().await;
    // It hears of both. Which one comes first does not matter.
    let mut heard = events.lock().unwrap().clone();
    heard.sort_unstable();
    assert_eq!(heard, ["down", "ready"]);
}

#[tokio::test(start_paused = true)]
async fn fails_what_waits_when_nothing_more_can_be_heard_from_a_worker() {
    let setup = Setup::new();
    setup.launcher.hangs_up.store(true, Ordering::Relaxed);
    let answer = setup.ask().await;
    assert_eq!(
        refusal(answer).await,
        "The retrieval worker exited before it was ready"
    );
    assert!(setup.has_crashed());
    assert!(!setup.client.is_running());
}

const SHUT_DOWN: &str = "The retrieval worker was shut down";

/// The app ends while a timer is on its way. Nothing of that counts against the worker.
#[tokio::test(start_paused = true)]
async fn counts_no_crash_for_a_worker_that_the_app_shut_down_while_its_time_ran_out() {
    // While the start's timer asks the app how it is.
    let setup = Setup::new();
    let (answer, worker) = setup.silent_worker().await;
    worker.was_not_scheduled().await;
    advance(READY_TIMEOUT).await;
    let client = setup.client.clone();
    *setup.app.at_question.lock().unwrap() = Some(Box::new(move || client.dispose()));
    advance(READY_TIMEOUT).await;
    assert_eq!(refusal(answer).await, SHUT_DOWN);
    assert_eq!((worker.kills(), setup.has_crashed()), (1, false));

    // As a call's timer fires.
    let setup = Setup::new();
    let worker = setup.ready_worker().await;
    let answer = setup.ask().await;
    let client = setup.client.clone();
    *setup.clock.at_next_reading.lock().unwrap() = Some(Box::new(move || client.dispose()));
    advance(INTERACTIVE_TIMEOUT).await;
    assert_eq!(refusal(answer).await, SHUT_DOWN);
    assert_eq!((worker.kills(), setup.has_crashed()), (1, false));

    // While the call's timer asks the databases who writes.
    let (setup, worker, answer) = worker_that_is_behind(None).await;
    let client = setup.client.clone();
    setup.client.set_write_lock_probe(Some(Arc::new(move || {
        client.dispose();
        Ok(false)
    })));
    advance(INTERACTIVE_TIMEOUT).await;
    assert_eq!(refusal(answer).await, SHUT_DOWN);
    assert_eq!((worker.kills(), setup.has_crashed()), (1, false));
}

/// Real time and several threads: the answer has to be heard while the timer's thread stands still.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn leaves_a_worker_alone_whose_answer_comes_as_the_time_runs_out() {
    const TIMEOUT: Duration = Duration::from_millis(500);
    const PATIENCE: Duration = Duration::from_secs(30);
    for asks_the_databases in [false, true] {
        let setup = Setup::new();
        setup.app.is_unfocused.store(true, Ordering::Relaxed);
        drop(setup.client.send("first", json!({}), CallTimeout::Never));
        let worker = setup.worker();
        for said in [
            json!({ "type": "appNapState", "state": "held" }),
            json!({ "type": "ready" }),
        ] {
            let said = serde_json::from_value(said).unwrap();
            worker
                .events
                .send(RetrievalWorkerEvent::Message(said))
                .unwrap();
        }
        let deadline = std::time::Instant::now() + PATIENCE;
        while worker.sent("request").is_empty() {
            assert!(std::time::Instant::now() < deadline, "it was never sent");
            tokio::time::sleep(Duration::from_millis(1)).await;
        }

        let (answered, hears) = std::sync::mpsc::channel::<()>();
        let events = worker.events.clone();
        let hears = Mutex::new(hears);
        let asked = Arc::clone(&worker);
        let answers = move || {
            // On a slow computer the time can run out before the request is written.
            let id = loop {
                let requests = asked.sent("request");
                if let Some(request) = requests.iter().find(|request| request["method"] == METHOD) {
                    break request["id"].clone();
                }
                std::thread::sleep(Duration::from_millis(1));
            };
            let reply = json!({ "type": "reply", "id": id, "ok": true, "result": "late" });
            let reply = serde_json::from_value(reply).unwrap();
            // From outside the runtime, or the task that hears it would wait for this very thread.
            std::thread::spawn(move || events.send(RetrievalWorkerEvent::Message(reply)))
                .join()
                .unwrap()
                .unwrap();
            hears.lock().unwrap().recv_timeout(PATIENCE).unwrap();
        };
        // In place before the call, whose time runs from when it is sent.
        if asks_the_databases {
            let answers = Mutex::new(Some(answers));
            setup.client.set_write_lock_probe(Some(Arc::new(move || {
                if let Some(answers) = answers.lock().unwrap().take() {
                    answers();
                }
                Ok(true)
            })));
        } else {
            // The call reads the time as it is sent, and again when its time has run out.
            let clock = Arc::clone(&setup.clock);
            *setup.clock.at_next_reading.lock().unwrap() = Some(Box::new(move || {
                *clock.at_next_reading.lock().unwrap() = Some(Box::new(answers));
            }));
        }
        let answer = setup
            .client
            .send(METHOD, json!({}), CallTimeout::After(TIMEOUT));
        let answer = tokio::spawn(async move {
            let answer = answer.await;
            answered.send(()).unwrap();
            answer
        });
        assert_eq!(answer.await.unwrap(), Ok(json!("late")));
        // The timer's task goes on for a moment after the answer.
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!((worker.kills(), setup.has_crashed()), (0, false));
    }
}

#[tokio::test(start_paused = true)]
async fn writes_what_the_worker_logs_at_its_level() {
    for is_packaged in [true, false] {
        let log = Log::listen();
        let setup = Setup::build(20, vec![0], Arc::new(|| None), is_packaged);
        let worker = setup.ready_worker().await;
        for (level, text) in [
            ("log", "said plainly"),
            ("info", "said for the record"),
            ("warn", "said as a warning"),
            ("error", "said as an error"),
        ] {
            worker
                .says(json!({ "type": "log", "level": level, "text": text }))
                .await;
        }
        log.assert_says(&["INFO", "[retrieval-worker] said plainly"], &[]);
        log.assert_says(&["INFO", "[retrieval-worker] said for the record"], &[]);
        log.assert_says(&["WARN", "[retrieval-worker] said as a warning"], &[]);
        if is_packaged {
            log.assert_says(&["ERROR", "[retrieval-worker] said as an error"], &[]);
        } else {
            // Its stderr is printed already.
            log.assert_says(&["said as a warning"], &["said as an error"]);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn writes_why_a_start_or_a_call_got_more_time() {
    let log = Log::listen();
    let setup = Setup::new();
    let _silent = setup.silent_worker().await;
    setup.is_held(36_000);
    advance(READY_TIMEOUT).await;
    log.assert_says(&["INFO", "ready timer fired 36 s late"], &[]);

    let setup = Setup::new();
    setup.ready_worker().await;
    setup.ask().await;
    setup.is_held(21_000);
    advance(INTERACTIVE_TIMEOUT).await;
    log.assert_says(&["INFO", "projects.summaries's timer fired 21 s late"], &[]);

    let (setup, _, _answer) = worker_that_is_behind(Some(Arc::new(|| Ok(false)))).await;
    advance(INTERACTIVE_TIMEOUT).await;
    log.assert_says(&["holds no write lock, left running (1 this run)"], &[]);
    setup.ask().await;
    advance(INTERACTIVE_TIMEOUT).await;
    log.assert_says(&["holds no write lock, left running (2 this run)"], &[]);
}
