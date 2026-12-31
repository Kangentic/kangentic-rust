//! `restart-policy.ts`: when a worker that crashed may start again, and what is told about the crash.
//!
//! A crash makes the next start wait, longer each time. After a few crashes in one window the service gives
//! up until the window has been quiet. Usage analytics hears of the first crash and of giving up, once each
//! per run. An error report goes out when the service gives up.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use indexmap::IndexMap;
use serde_json::{Map, Value, json};

use crate::clock::{Clock, SystemClock};
use crate::lock;
use crate::telemetry::{HandledError, Telemetry};
use crate::utility_process::late_timer::LateTimerBucket;
use crate::utility_process::stderr_tail::{
    STDERR_SUMMARY_LENGTH, StderrSource, summarize_stderr_tail, watchdog_line,
};
use kangentic_shared_types::text_enum;

/// The waits before each new start. The last one repeats.
pub const DEFAULT_BACKOFF_MS: [i64; 3] = [1_000, 5_000, 15_000];

/// How long the log line and the report wait for the last of a dead worker's stderr.
pub const STDERR_DRAIN_BOUND: Duration = Duration::from_millis(500);

const DEFAULT_MAX_CRASHES: usize = 3;
const DEFAULT_DECAY_MS: i64 = 5 * 60_000;
const NO_STDERR: &str = "(no stderr captured)";

/// What Node prints for a native module it could not load.
const LOAD_FAILURE_CODE: &str = "ERR_DLOPEN_FAILED";

text_enum! {
    /// `UtilityCrashCause`: why a worker counts as crashed.
    pub enum UtilityCrashCause {
        Exit = "exit",
        ForkFailed = "fork_failed",
        ReadyTimeout = "ready_timeout",
        RequestTimeout = "request_timeout",
    }
}

text_enum! {
    /// `ProcessAppNapState` of `src/main/platform/app-nap-activity.ts`: whether macOS was told to let a
    /// worker run at full speed.
    pub enum ProcessAppNapState {
        Held = "held",
        None = "none",
        Unsupported = "unsupported",
        Failed = "failed",
        Unreported = "unreported",
    }
}

/// Which of a run's two events was sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum CrashPhase {
    First,
    Latched,
}

impl CrashPhase {
    const fn as_str(self) -> &'static str {
        match self {
            Self::First => "first",
            Self::Latched => "latched",
        }
    }
}

/// `UtilityCrashDetail`: what a caller knows of a crash beyond its exit code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UtilityCrashDetail {
    /// See [`UtilityCrashCause`].
    pub cause: UtilityCrashCause,
    /// The request that got no answer. A fixed name, because it is reported.
    pub method: Option<String>,
    /// The other requests that were waiting, fixed names too.
    pub pending_methods: Vec<String>,
    /// For a worker that was never ready: whether it launched at all.
    pub spawned: Option<bool>,
    /// For a worker that was never ready: how late the timer fired.
    pub ready_timer_late: Option<LateTimerBucket>,
    /// For a request with no answer: how late the timer fired.
    pub request_timer_late: Option<LateTimerBucket>,
    /// What the worker last said of App Nap.
    pub app_nap_activity: Option<ProcessAppNapState>,
    /// Whether the worker's watchdog wrote that the process did not run.
    pub worker_not_scheduled: Option<bool>,
}

impl UtilityCrashDetail {
    /// A cause and nothing else.
    #[must_use]
    pub const fn new(cause: UtilityCrashCause) -> Self {
        Self {
            cause,
            method: None,
            pending_methods: Vec::new(),
            spawned: None,
            ready_timer_late: None,
            request_timer_late: None,
            app_nap_activity: None,
            worker_not_scheduled: None,
        }
    }
}

/// `UtilityRestartPolicyOptions`
#[derive(Clone)]
pub struct UtilityRestartPolicyOptions {
    /// The worker's name, which the reports carry.
    pub service: String,
    /// How many crashes in one window make the service give up.
    pub max_crashes: usize,
    /// See [`DEFAULT_BACKOFF_MS`].
    pub backoff_ms: Vec<i64>,
    /// A window ends after this long without a crash.
    pub decay_ms: i64,
    /// The time of day.
    pub clock: Arc<dyn Clock>,
    /// Report the first crash of a run as well.
    pub report_first_crash: bool,
    /// Give up for the whole run once a native module could not be loaded.
    pub latch_on_load_failure: bool,
}

impl UtilityRestartPolicyOptions {
    /// The original's defaults.
    #[must_use]
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
            max_crashes: DEFAULT_MAX_CRASHES,
            backoff_ms: DEFAULT_BACKOFF_MS.to_vec(),
            decay_ms: DEFAULT_DECAY_MS,
            clock: Arc::new(SystemClock),
            report_first_crash: false,
            latch_on_load_failure: false,
        }
    }
}

/// What has been told in this run of the app, by service. The app has one, which every policy shares: a
/// policy is made anew whenever its client is, and that must not tell it all again.
#[derive(Default)]
pub struct UtilityCrashRun(Mutex<RunState>);

#[derive(Default)]
struct RunState {
    tracked_phases: HashSet<(String, CrashPhase)>,
    first_crash_reported: HashSet<String>,
    /// What the user is shown, for each service whose native module could not be loaded.
    load_failures: HashMap<String, String>,
}

/// `UtilityRestartPolicy`. A clone is the same policy.
#[derive(Clone)]
pub struct UtilityRestartPolicy {
    options: Arc<UtilityRestartPolicyOptions>,
    telemetry: Arc<dyn Telemetry>,
    run: Arc<UtilityCrashRun>,
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    crash_count: usize,
    last_crash_at: Option<i64>,
    records: Vec<Arc<CrashRecord>>,
    reported_latch: bool,
}

struct CrashRecord {
    detail: UtilityCrashDetail,
    exit_code: Option<i64>,
    stderr: Option<Arc<dyn StderrSource>>,
}

/// What a crash still has to tell once its stderr has ended.
struct Announcement {
    record: Arc<CrashRecord>,
    crash_number: usize,
    /// Every crash of the window, when this one made the service give up.
    latched: Option<Vec<Arc<CrashRecord>>>,
    reports_first: bool,
}

impl UtilityRestartPolicy {
    /// A policy with no crash behind it.
    #[must_use]
    pub fn new(
        options: UtilityRestartPolicyOptions,
        telemetry: Arc<dyn Telemetry>,
        run: Arc<UtilityCrashRun>,
    ) -> Self {
        Self {
            options: Arc::new(options),
            telemetry,
            run,
            state: Arc::default(),
        }
    }

    /// `exhausted`: whether the service has given up.
    #[must_use]
    pub fn exhausted(&self) -> bool {
        self.load_failed() || self.current().crash_count >= self.options.max_crashes
    }

    /// `loadFailed`: whether it gave up for the whole run.
    #[must_use]
    pub fn load_failed(&self) -> bool {
        self.options.latch_on_load_failure
            && (self.known_load_failure().is_some() || self.latch_load_failure())
    }

    /// `maySpawn()`
    #[must_use]
    pub fn may_spawn(&self) -> bool {
        if self.exhausted() {
            return false;
        }
        let state = lock(&self.state);
        let Some(last_crash_at) = state.last_crash_at else {
            return true;
        };
        let longest = self.options.backoff_ms.len();
        let wait_ms = state
            .crash_count
            .min(longest)
            .checked_sub(1)
            .map_or(0, |index| self.options.backoff_ms[index]);
        self.options.clock.now_ms() - last_crash_at >= wait_ms
    }

    /// `recordCrash(exitCode, stderr, detail)`. A crash with no detail is an exit. The count and the events
    /// are done when this returns. The log line and the report wait for the end of the stderr, which needs
    /// a tokio runtime.
    pub fn record_crash(
        &self,
        exit_code: Option<i64>,
        stderr: Option<Arc<dyn StderrSource>>,
        detail: Option<UtilityCrashDetail>,
    ) {
        let record = Arc::new(CrashRecord {
            detail: detail.unwrap_or_else(|| UtilityCrashDetail::new(UtilityCrashCause::Exit)),
            exit_code,
            stderr,
        });
        if record.detail.cause == UtilityCrashCause::Exit {
            self.telemetry
                .worker_ended(&self.options.service, exit_code);
        }
        let mut state = self.current();
        state.crash_count += 1;
        state.last_crash_at = Some(self.options.clock.now_ms());
        state.records.push(Arc::clone(&record));
        let over = state.records.len().saturating_sub(self.options.max_crashes);
        state.records.drain(..over);
        let crash_number = state.crash_count;
        let latches_now = crash_number >= self.options.max_crashes && !state.reported_latch;
        state.reported_latch |= latches_now;
        let latched = latches_now.then(|| state.records.clone());
        drop(state);

        self.track_crash_once(CrashPhase::First, &record);
        if latches_now {
            self.track_crash_once(CrashPhase::Latched, &record);
        }
        let reports_first = self.options.report_first_crash
            && !latches_now
            && lock(&self.run.0)
                .first_crash_reported
                .insert(self.options.service.clone());
        let drained = record
            .stderr
            .as_ref()
            .and_then(|stderr| stderr.when_drained(STDERR_DRAIN_BOUND));
        let announcement = Announcement {
            record,
            crash_number,
            latched,
            reports_first,
        };
        match drained {
            None => self.announce(&announcement),
            Some(drained) => {
                let policy = self.clone();
                tokio::spawn(async move {
                    drained.await;
                    policy.announce(&announcement);
                });
            }
        }
    }

    /// `latestStderr()`: what the newest crash that printed anything printed.
    #[must_use]
    pub fn latest_stderr(&self) -> Option<String> {
        let records = lock(&self.state).records.clone();
        records
            .iter()
            .rev()
            .filter_map(|record| record.stderr.as_ref())
            .map(|stderr| stderr.snapshot())
            .find(|text| !text.is_empty())
    }

    /// `lastCrashDescription`: the newest crash in words for the user.
    #[must_use]
    pub fn last_crash_description(&self) -> Option<String> {
        if self.load_failed() {
            return self.known_load_failure();
        }
        let newest = self.current().records.last().cloned()?;
        Some(describe_crash_with_stderr(
            &newest,
            &self.latest_stderr().unwrap_or_default(),
        ))
    }

    /// `reset()`: forget the crashes. What this run has told stays told.
    pub fn reset(&self) {
        *lock(&self.state) = State::default();
    }

    /// The state, emptied first when the window has been quiet long enough.
    fn current(&self) -> std::sync::MutexGuard<'_, State> {
        let mut state = lock(&self.state);
        if state
            .last_crash_at
            .is_some_and(|at| self.options.clock.now_ms() - at >= self.options.decay_ms)
        {
            *state = State::default();
        }
        state
    }

    fn known_load_failure(&self) -> Option<String> {
        lock(&self.run.0)
            .load_failures
            .get(&self.options.service)
            .cloned()
    }

    /// `latchIfLoadFailed()`: looks at the newest crash each time it is asked, because its stderr can arrive
    /// late.
    fn latch_load_failure(&self) -> bool {
        let state = lock(&self.state);
        let (newest, crash_count) = (state.records.last().cloned(), state.crash_count);
        drop(state);
        let Some(newest) = newest else {
            return false;
        };
        let stderr = newest
            .stderr
            .as_ref()
            .map(|stderr| stderr.snapshot())
            .unwrap_or_default();
        if !stderr.contains(LOAD_FAILURE_CODE) {
            return false;
        }
        let failure = describe_crash_with_stderr(&newest, &stderr);
        // The text of the first one stays, also when two calls look at the same time.
        let is_first = match lock(&self.run.0)
            .load_failures
            .entry(self.options.service.clone())
        {
            Entry::Vacant(unknown) => {
                unknown.insert(failure);
                true
            }
            Entry::Occupied(_) => false,
        };
        if is_first {
            self.track_crash_once(CrashPhase::Latched, &newest);
            self.report_load_failure(&newest, crash_count);
        }
        true
    }

    fn announce(&self, announcement: &Announcement) {
        let Announcement {
            record,
            crash_number,
            latched,
            reports_first,
        } = announcement;
        tracing::warn!("{}", self.log_line(record, *crash_number));
        if self.load_failed() {
            return;
        }
        if let Some(crashes) = latched {
            self.report_latch(record, *crash_number, crashes);
        } else if *reports_first {
            self.report_first(record, *crash_number);
        }
    }

    fn log_line(&self, record: &CrashRecord, crash_number: usize) -> String {
        let printed = self
            .latest_stderr()
            .map_or_else(|| NO_STDERR.to_owned(), |tail| format!("\n{tail}"));
        format!(
            "[utility-process] {} {} (crash {crash_number} of {}) {printed}",
            self.options.service,
            describe_crash_for_people(record),
            self.options.max_crashes,
        )
    }

    fn report_latch(
        &self,
        record: &CrashRecord,
        crash_number: usize,
        crashes: &[Arc<CrashRecord>],
    ) {
        let mut context = self.report_context(record, crash_number);
        let crashes: Vec<String> = crashes
            .iter()
            .map(|crash| {
                self.telemetry
                    .redact_event_text(&describe_crash_record(crash))
            })
            .collect();
        context.insert("crashes".to_owned(), json!(crashes));
        self.report(
            format!(
                "{} worker exited repeatedly (exit code {})",
                self.options.service,
                exit_code_text(record)
            ),
            self.report_tags(record, crash_number),
            context,
            &[
                "utility-process-latched",
                &self.options.service,
                record.detail.cause.as_str(),
            ],
        );
    }

    fn report_first(&self, record: &CrashRecord, crash_number: usize) {
        let mut tags = self.report_tags(record, crash_number);
        tags.insert("phase".to_owned(), CrashPhase::First.as_str().to_owned());
        self.report(
            format!(
                "{} worker exited (exit code {})",
                self.options.service,
                exit_code_text(record)
            ),
            tags,
            self.report_context(record, crash_number),
            &[
                "utility-process-first-crash",
                &self.options.service,
                record.detail.cause.as_str(),
            ],
        );
    }

    fn report_load_failure(&self, record: &CrashRecord, crash_number: usize) {
        let mut tags = self.report_tags(record, crash_number);
        tags.insert("code".to_owned(), LOAD_FAILURE_CODE.to_owned());
        self.report(
            format!(
                "{} worker could not load a native module ({LOAD_FAILURE_CODE})",
                self.options.service
            ),
            tags,
            self.report_context(record, crash_number),
            &[
                "handled-env",
                "utility-process-load-failed",
                &self.options.service,
                LOAD_FAILURE_CODE,
            ],
        );
    }

    fn report(
        &self,
        message: String,
        tags: IndexMap<String, String>,
        context: Map<String, Value>,
        fingerprint: &[&str],
    ) {
        self.telemetry.report_handled_error(HandledError {
            message,
            tags,
            contexts: Map::from_iter([("utility_process".to_owned(), Value::Object(context))]),
            fingerprint: fingerprint.iter().map(|word| (*word).to_owned()).collect(),
        });
    }

    fn report_tags(&self, record: &CrashRecord, crash_number: usize) -> IndexMap<String, String> {
        let detail = &record.detail;
        let optional = [
            ("spawned", detail.spawned.map(yes_or_no)),
            (
                "ready_timer_late",
                detail.ready_timer_late.map(LateTimerBucket::as_str),
            ),
            (
                "request_timer_late",
                detail.request_timer_late.map(LateTimerBucket::as_str),
            ),
        ];
        [
            ("source", "utility_process".to_owned()),
            ("service", self.options.service.clone()),
            ("exitCode", exit_code_text(record)),
            ("crashCount", crash_number.to_string()),
            ("cause", detail.cause.to_string()),
        ]
        .into_iter()
        .chain(
            optional
                .into_iter()
                .filter_map(|(name, value)| Some((name, value?.to_owned()))),
        )
        .map(|(name, value)| (name.to_owned(), value))
        .collect()
    }

    /// `UtilityProcessReportContext`
    fn report_context(&self, record: &CrashRecord, crash_number: usize) -> Map<String, Value> {
        let stderr = self.latest_stderr().unwrap_or_else(|| NO_STDERR.to_owned());
        let mut context = Map::from_iter([
            ("service".to_owned(), json!(self.options.service)),
            ("exitCode".to_owned(), json!(record.exit_code)),
            ("crashCount".to_owned(), json!(crash_number)),
            (
                "stderrTail".to_owned(),
                json!(self.telemetry.redact_event_text(&stderr)),
            ),
        ]);
        if let Some(activity) = record.detail.app_nap_activity {
            context.insert("appNapActivity".to_owned(), json!(activity));
        }
        context
    }

    fn track_crash_once(&self, phase: CrashPhase, record: &CrashRecord) {
        let is_new = lock(&self.run.0)
            .tracked_phases
            .insert((self.options.service.clone(), phase));
        if !is_new {
            return;
        }
        let properties = Map::from_iter([
            ("service".to_owned(), json!(self.options.service)),
            ("exitCode".to_owned(), json!(record.exit_code.unwrap_or(-1))),
            ("cause".to_owned(), json!(record.detail.cause)),
            ("phase".to_owned(), json!(phase.as_str())),
        ]);
        self.telemetry
            .track_event("utility_worker_crashed", properties);
    }
}

fn exit_code_text(record: &CrashRecord) -> String {
    record
        .exit_code
        .map_or_else(|| "unknown".to_owned(), |code| code.to_string())
}

const fn yes_or_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

fn describe_crash_for_people(record: &CrashRecord) -> String {
    match (record.detail.cause, record.detail.method.as_deref()) {
        (UtilityCrashCause::Exit, _) => format!("exited with code {}", exit_code_text(record)),
        (UtilityCrashCause::ForkFailed, _) => "failed to start".to_owned(),
        (UtilityCrashCause::ReadyTimeout, _) => "did not start in time".to_owned(),
        (UtilityCrashCause::RequestTimeout, None | Some("")) => "did not answer in time".to_owned(),
        (UtilityCrashCause::RequestTimeout, Some(method)) => {
            format!("did not answer {method} in time")
        }
    }
}

fn describe_crash_with_stderr(record: &CrashRecord, stderr: &str) -> String {
    let what_happened = describe_crash_for_people(record);
    match summarize_stderr_tail(stderr, STDERR_SUMMARY_LENGTH) {
        Some(summary) => format!("{what_happened}: {summary}"),
        None => what_happened,
    }
}

/// `describeCrashRecord(record)`: one crash as one line of the report.
fn describe_crash_record(record: &CrashRecord) -> String {
    let detail = &record.detail;
    let mut parts = vec![detail.cause.to_string()];
    if let Some(code) = record.exit_code {
        parts.push(format!("code={code}"));
    }
    if let Some(method) = detail.method.as_deref().filter(|method| !method.is_empty()) {
        parts.push(format!("method={method}"));
    }
    if !detail.pending_methods.is_empty() {
        let mut counts: IndexMap<&str, usize> = IndexMap::new();
        for method in &detail.pending_methods {
            *counts.entry(method).or_default() += 1;
        }
        let pending: Vec<String> = counts
            .into_iter()
            .map(|(method, count)| match count {
                1 => method.to_owned(),
                count => format!("{method}({count})"),
            })
            .collect();
        parts.push(format!("pending={}", pending.join(",")));
    }
    if let Some(spawned) = detail.spawned {
        parts.push(format!("spawned={}", yes_or_no(spawned)));
    }
    if let Some(late) = detail.ready_timer_late {
        parts.push(format!("ready_timer_late={late}"));
    }
    if let Some(late) = detail.request_timer_late {
        parts.push(format!("request_timer_late={late}"));
    }
    if let Some(gap) = detail.worker_not_scheduled {
        parts.push(format!("worker_gap={}", yes_or_no(gap)));
    }
    if let Some(activity) = detail.app_nap_activity {
        parts.push(format!("app_nap={activity}"));
    }
    let printed = record.stderr.as_ref().map(|stderr| stderr.snapshot());
    if let Some(held) = printed.as_deref().and_then(watchdog_line) {
        parts.push(format!("watchdog=\"{held}\""));
    }
    parts.join(" ")
}

#[cfg(test)]
#[path = "restart_policy_tests.rs"]
mod tests;
