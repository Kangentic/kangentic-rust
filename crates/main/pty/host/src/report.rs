//! `pty-host-report.ts`: what the app reports of the host.

use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};

use indexmap::IndexMap;
use kangentic_agent_common::files::Files;
use kangentic_agent_common::utility_process::restart_policy::ProcessAppNapState;
use kangentic_agent_common::utility_process::stderr_tail::{
    DEFAULT_STDERR_TAIL_BYTES, watchdog_line, watchdog_line_count,
};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports, ReportDetails, send_handled_failure,
};
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_analytics::analytics::run_uptime::AtomicWriteJson;
use kangentic_shared_content::error_reporting::handled_error_copy::ErrorCode;
use kangentic_shared_domain::js;
use kangentic_shared_domain::missing_file::is_not_found;
use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::lock;
use crate::protocol::{HandledErrorCode, HostError};
use crate::words::words;

const SOURCE: &str = "pty_host";

/// The file a heartbeat still open at quit is written to, in the app's own folder.
pub const PTY_HOST_STALL_AT_QUIT_FILE_NAME: &str = "pty-host-stall-at-quit.json";

/// In UTF-16 units.
const MAX_RECORDED_STDERR: usize = 2 * DEFAULT_STDERR_TAIL_BYTES;
const MAX_RECORDED_IN_FLIGHT: usize = 16;
const MAX_METHOD_NAME: usize = 40;

words! {
    /// `PtyHostHeartbeatStallOutcome`: how a heartbeat ended that was not answered in time.
    pub enum StallOutcome {
        Answered = "answered",
        HostExited = "host_exited",
        NoAnswer = "no_answer",
        Shutdown = "shutdown",
    }
}

/// `PtyHostHeartbeatStall`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeartbeatStall {
    pub unanswered_ms: Number,
    pub outcome: StallOutcome,
    /// `None` when the answer never came.
    pub answered_after_ms: Option<Number>,
    /// How late the timer fired that found it.
    pub timer_late_ms: Number,
    /// The requests that waited too.
    pub in_flight: Vec<String>,
    pub stderr_tail: String,
    /// How many lines of the host's watchdog there were when the heartbeat went out.
    pub watchdog_lines_before: Number,
    pub host_app_nap_activity: ProcessAppNapState,
}

/// `StallStderrFacts`: which lines the host wrote during a stall.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StallStderrFacts {
    /// Its own work held it up.
    pub new_held_lines: bool,
    /// The operating system did not run it.
    pub new_not_scheduled_lines: bool,
}

/// What the reports need of the app.
pub struct ReportParts {
    pub reports: Arc<dyn ErrorReports>,
    /// `runStateTags()`
    pub run_state_tags: Box<dyn Fn() -> Tags + Send + Sync>,
    /// `noteAppNapProcessFailure()`
    pub note_app_nap_process_failure: Box<dyn Fn() + Send + Sync>,
    /// `redactEventText(text)`
    pub redact_event_text: Box<dyn Fn(&str) -> String + Send + Sync>,
    pub atomic_write_json: AtomicWriteJson,
    pub files: Arc<dyn Files>,
}

#[derive(Default)]
struct Told {
    heartbeat_stall: bool,
    os_scheduling_stalls: u32,
}

/// The reports of one run of the app.
pub struct PtyHostReports {
    parts: ReportParts,
    failures: ChokepointReporter,
    told: Mutex<Told>,
}

impl PtyHostReports {
    #[must_use]
    pub fn new(parts: ReportParts) -> Self {
        Self {
            failures: ChokepointReporter::new(SOURCE, Arc::clone(&parts.reports)),
            parts,
            told: Mutex::default(),
        }
    }

    /// `reportPtyHostHandledError(event)`
    pub fn handled_error(&self, code: HandledErrorCode, error: &HostError) {
        if code.is_app_nap_failure() {
            (self.parts.note_app_nap_process_failure)();
        }
        let mut facts = Caught::named(&error.0.name, &error.0.message)
            .facts()
            .clone();
        facts.error.code = error.0.code.clone().map(ErrorCode::Text);
        facts.error.errno = error.0.errno;
        let caught = Caught::new(facts, None);
        let details = ChokepointDetails {
            tags: tags([("code", code.as_str())]),
            ..ChokepointDetails::default()
        };
        self.failures.report(&caught, details);
    }

    /// `reportPtyHostHeartbeatStall(stall)`: the first of a run.
    pub fn heartbeat_stall(&self, stall: &HeartbeatStall) {
        if !std::mem::replace(&mut lock(&self.told).heartbeat_stall, true) {
            self.send_heartbeat_stall(stall);
        }
    }

    fn send_heartbeat_stall(&self, stall: &HeartbeatStall) {
        let error = Caught::named(
            "PtyHostHeartbeatStallError",
            "The pty host did not answer a heartbeat",
        );
        let stderr_tail = (self.parts.redact_event_text)(&stall.stderr_tail);
        let has_new_line =
            Number::from(watchdog_line_count(&stderr_tail)) > stall.watchdog_lines_before;
        let held_step = has_new_line.then(|| watchdog_line(&stderr_tail)).flatten();
        let host = IndexMap::from(
            [
                ("unansweredMs", json!(stall.unanswered_ms)),
                ("outcome", json!(stall.outcome)),
                ("answeredAfterMs", json!(stall.answered_after_ms)),
                ("neverAnswered", json!(stall.answered_after_ms.is_none())),
                ("timerLateMs", json!(stall.timer_late_ms)),
                ("inFlight", json!(stall.in_flight)),
                ("heldStep", json!(held_step)),
                ("hostAppNapActivity", json!(stall.host_app_nap_activity)),
            ]
            .map(|(key, value)| (key.to_owned(), value)),
        );
        let captured = if stderr_tail.is_empty() {
            "(no stderr captured)"
        } else {
            &stderr_tail
        };
        let process = IndexMap::from([
            ("service".to_owned(), json!("kangentic-pty-host")),
            ("stderrTail".to_owned(), json!(captured)),
        ]);
        let details = ReportDetails {
            tags: tags([
                ("code", "heartbeat_stall"),
                ("outcome", stall.outcome.as_str()),
            ]),
            contexts: IndexMap::from([
                ("pty_host".to_owned(), host),
                ("utility_process".to_owned(), process),
            ]),
            fingerprint: Some(vec!["pty-host".to_owned(), "heartbeat-stall".to_owned()]),
            ..ReportDetails::default()
        };
        send_handled_failure(&*self.parts.reports, SOURCE, &error, details);
    }

    /// `isOsSchedulingStall(...)`: the operating system held an app in the background, which is no failure.
    #[must_use]
    pub fn is_os_scheduling_stall(
        &self,
        outcome: StallOutcome,
        host_app_nap_activity: ProcessAppNapState,
        is_agent_working: bool,
        stderr: StallStderrFacts,
    ) -> bool {
        outcome == StallOutcome::Answered
            && !stderr.new_held_lines
            && stderr.new_not_scheduled_lines
            && self.stall_may_be_os_scheduling(host_app_nap_activity, is_agent_working)
    }

    /// `stallMayBeOsScheduling(hostAppNapActivity, agentWorking)`
    #[must_use]
    pub fn stall_may_be_os_scheduling(
        &self,
        host_app_nap_activity: ProcessAppNapState,
        is_agent_working: bool,
    ) -> bool {
        os_may_hold(
            &(self.parts.run_state_tags)(),
            host_app_nap_activity,
            is_agent_working,
        )
    }

    /// `appMayBeDescheduled()`
    #[must_use]
    pub fn app_may_be_descheduled(&self) -> bool {
        let tags = (self.parts.run_state_tags)();
        tag(&tags, "app_nap_activity") == "held" && tag(&tags, "app_focused") == "no"
    }

    /// `notePtyHostOsSchedulingStall(answeredAfterMs)`: a stall that is logged and not reported.
    pub fn note_os_scheduling_stall(&self, answered_after_ms: Option<i64>) {
        let count = {
            let mut told = lock(&self.told);
            told.os_scheduling_stalls += 1;
            told.os_scheduling_stalls
        };
        tracing::info!("{}", os_scheduling_sentence(answered_after_ms, count));
    }

    /// `recordPtyHostStallAtQuit(filePath, stall)`: nothing is sent while the app quits, so the next start does.
    ///
    /// # Errors
    /// When the file could not be written.
    pub fn record_stall_at_quit(&self, file: &Path, stall: &HeartbeatStall) -> io::Result<()> {
        (self.parts.atomic_write_json)(file, &json!(stall))
    }

    /// `reportPtyHostStallFromLastRun(filePath)`. A stall of this run is still reported after it.
    ///
    /// # Errors
    /// When the file could not be deleted. Nothing is sent then, or each start would send it again.
    pub fn stall_from_last_run(&self, file: &str) -> io::Result<()> {
        let Ok(contents) = self.parts.files.read(file) else {
            return Ok(());
        };
        if let Err(error) = self.parts.files.remove_file(file)
            && !is_not_found(&error)
        {
            return Err(error);
        }
        let recorded = kangentic_remote_link::json::parse(&contents).ok();
        if let Some(stall) = recorded.as_ref().and_then(recorded_stall) {
            self.send_heartbeat_stall(&stall);
        }
        Ok(())
    }
}

fn tags<const COUNT: usize>(tags: [(&str, &str); COUNT]) -> Tags {
    IndexMap::from(tags.map(|(key, value)| (key.to_owned(), value.to_owned())))
}

fn tag<'tags>(tags: &'tags Tags, key: &str) -> &'tags str {
    tags.get(key).map_or("", String::as_str)
}

/// `isHeldOrNone(state)`
pub(crate) fn is_held_or_none(state: &str) -> bool {
    matches!(state, "held" | "none")
}

fn os_may_hold(
    tags: &Tags,
    host_app_nap_activity: ProcessAppNapState,
    is_agent_working: bool,
) -> bool {
    let (app, host) = (
        tag(tags, "app_nap_activity"),
        host_app_nap_activity.as_str(),
    );
    tag(tags, "app_focused") == "no"
        && is_held_or_none(host)
        && is_held_or_none(app)
        && ((host == "held" && app == "held") || !is_agent_working)
}

fn os_scheduling_sentence(answered_after_ms: Option<i64>, count: u32) -> String {
    let after =
        answered_after_ms.map_or_else(String::new, |elapsed| format!(" after {elapsed} ms"));
    format!(
        "[pty-host] answered a heartbeat{after}; the OS did not run it, with the app in the background and every App Nap activity held or no agent working, so it is not reported ({count} this run)"
    )
}

/// `parseRecordedStall(value)`: anybody can edit the file, so only what a run could have written is sent.
fn recorded_stall(value: &Value) -> Option<HeartbeatStall> {
    let record = value.as_object()?;
    let count = |key: &str| {
        let number = record.get(key)?.as_f64()?;
        (number.is_finite() && number >= 0.0).then(|| Number::new(number))
    };
    let is_open_at_quit = record.get("outcome")?.as_str()? == StallOutcome::Shutdown.as_str()
        && record.get("answeredAfterMs")?.is_null();
    if !is_open_at_quit {
        return None;
    }
    let is_method_name = |name: &&str| {
        (1..=MAX_METHOD_NAME).contains(&name.len())
            && name.bytes().all(|byte| byte.is_ascii_alphabetic())
    };
    let in_flight = record.get("inFlight")?.as_array()?.iter();
    let app_nap = record.get("hostAppNapActivity");
    Some(HeartbeatStall {
        unanswered_ms: count("unansweredMs")?,
        outcome: StallOutcome::Shutdown,
        answered_after_ms: None,
        timer_late_ms: count("timerLateMs")?,
        in_flight: in_flight
            .filter_map(Value::as_str)
            .filter(is_method_name)
            .take(MAX_RECORDED_IN_FLIGHT)
            .map(str::to_owned)
            .collect(),
        stderr_tail: js::last_units(record.get("stderrTail")?.as_str()?, MAX_RECORDED_STDERR)
            .to_owned(),
        watchdog_lines_before: count("watchdogLinesBefore")?,
        host_app_nap_activity: app_nap
            .and_then(|state| ProcessAppNapState::deserialize(state).ok())
            .unwrap_or(ProcessAppNapState::Unreported),
    })
}

#[cfg(test)]
mod tests;
