//! `task-reap-failure-report.ts`: a clean-up of what a task left running that did not work.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::client::sanitize_error_message;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails, ReportLevel};
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_analytics::analytics::umami::{PropValue, UmamiProps};
use kangentic_analytics::analytics::usage::UsageEvents;
use kangentic_pty_host::request_errors::{HostRequestError, RequestCause};
use kangentic_pty_host::scheduling_gap::{GapMark, GapSource, SchedulingGap};
use kangentic_pty_lifecycle::main_thread::MainThread;
use kangentic_pty_output::process_tag::reap::{ReapFailureCode, ReapPass};
use kangentic_pty_output::process_tag::scan::ToolFailureCause;
use kangentic_shared_content::error_reporting::breadcrumbs::redact_paths;
use serde_json::json;

use super::launch::facts::PutTag;
use super::settled_host_gap;
use crate::words::words;

words! {
    /// `TaskReapFailure`
    pub enum TaskReapFailure {
        ReaderLoad = "reader_load",
        EmptyScan = "empty_scan",
        ProcessList = "process_list",
        WindowList = "window_list",
        ConnectionList = "connection_list",
        ReapError = "reap_error",
        HostTimeout = "host_timeout",
        HostExited = "host_exited",
        /// The host answered with an error.
        HostError = "host_error",
        WslError = "wsl_error",
    }
}

impl From<ReapFailureCode> for TaskReapFailure {
    fn from(code: ReapFailureCode) -> Self {
        match code {
            ReapFailureCode::ReaderLoad => Self::ReaderLoad,
            ReapFailureCode::EmptyScan => Self::EmptyScan,
            ReapFailureCode::ProcessList => Self::ProcessList,
            ReapFailureCode::WindowList => Self::WindowList,
            ReapFailureCode::ConnectionList => Self::ConnectionList,
            ReapFailureCode::ReapError => Self::ReapError,
        }
    }
}

/// `hostFailureCodeOf(error)`
impl From<&HostRequestError> for TaskReapFailure {
    fn from(error: &HostRequestError) -> Self {
        match error.cause() {
            Some(RequestCause::HostTimeout) => Self::HostTimeout,
            Some(RequestCause::HostExited) => Self::HostExited,
            None => Self::HostError,
        }
    }
}

words! {
    pub enum TaskReapStage {
        /// The clean-up at the end of a task.
        Reap = "reap",
        /// The user's own Stop of one process.
        Stop = "stop",
    }
}

words! {
    /// Who asked for the clean-up.
    pub enum TaskReapCaller {
        DoneMove = "done_move",
        TaskCleanup = "task_cleanup",
        McpDelete = "mcp_delete",
        ProjectDelete = "project_delete",
        StartupSweep = "startup_sweep",
        CommandTerminal = "command_terminal",
        LostCommandTerminal = "lost_command_terminal",
        LeftoverList = "leftover_list",
    }
}

words! {
    /// What came of a clean-up that was to follow.
    pub enum LaterReapOutcome {
        Failed = "failed",
        Done = "done",
        /// It did not run.
        Skipped = "skipped",
        /// None was to follow.
        NoneDue = "none_due",
    }
}

/// `HeldTaskReapReport`: one failure.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskReapReport {
    pub stage: TaskReapStage,
    pub code: TaskReapFailure,
    pub caller: TaskReapCaller,
    /// Why the program that reads other programs' tags did not load.
    pub load_error: Option<String>,
    pub pass: Option<ReapPass>,
    pub cause: Option<ToolFailureCause>,
    pub host_gap: Option<SchedulingGap>,
    pub retried: bool,
}

/// `TaskReapFailureToSettle`
pub struct TaskReapFailureToSettle {
    /// Its `host_gap` is looked up here.
    pub report: TaskReapReport,
    pub hold: Option<Rc<TaskReapReportHold>>,
    pub host_gap_mark: GapMark,
    pub may_retry: bool,
}

/// `TaskReapFailureSettlement`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskReapFailureSettlement {
    /// Nothing was reported. The caller tries again.
    Retry,
    Counted,
    Reported,
}

impl TaskReapFailureToSettle {
    fn ran_out_of_time(&self) -> bool {
        self.report.cause == Some(ToolFailureCause::Timeout)
            || self.report.code == TaskReapFailure::HostTimeout
    }

    /// `mayAskForRetry(failure)`: the first look at the processes was slow, and nothing was ended yet.
    #[must_use]
    pub fn may_ask_for_retry(&self) -> bool {
        self.may_retry
            && self.report.stage == TaskReapStage::Reap
            && self.report.pass == Some(ReapPass::First)
            && self.report.cause == Some(ToolFailureCause::Timeout)
    }
}

/// `holdOutcomeAfterReap(attempt, finished)`: what the reports that wait for a later clean-up are told.
/// `None` when that one is still to run.
#[must_use]
pub const fn hold_outcome_after_reap(
    is_later_attempt: bool,
    is_finished: bool,
) -> Option<LaterReapOutcome> {
    match (is_later_attempt, is_finished) {
        (true, true) => Some(LaterReapOutcome::Done),
        (true, false) => Some(LaterReapOutcome::Failed),
        (false, true) => Some(LaterReapOutcome::NoneDue),
        (false, false) => None,
    }
}

const fn pass_word(pass: ReapPass) -> &'static str {
    match pass {
        ReapPass::First => "first",
        ReapPass::Second => "second",
        ReapPass::Last => "last",
    }
}

/// The reports, and what was reported in this run. The app has one.
pub struct TaskReapReporter {
    main: MainThread,
    errors: Arc<dyn ErrorReports>,
    usage: Arc<dyn UsageEvents>,
    host_gap: Arc<dyn GapSource>,
    platform: Platform,
    reported: RefCell<HashSet<String>>,
    counted_host_not_scheduled: RefCell<HashSet<String>>,
    counted_behind_later_reap: RefCell<HashSet<String>>,
}

impl TaskReapReporter {
    #[must_use]
    pub fn new(
        main: MainThread,
        errors: Arc<dyn ErrorReports>,
        usage: Arc<dyn UsageEvents>,
        host_gap: Arc<dyn GapSource>,
        platform: Platform,
    ) -> Rc<Self> {
        Rc::new(Self {
            main,
            errors,
            usage,
            host_gap,
            platform,
            reported: RefCell::default(),
            counted_host_not_scheduled: RefCell::default(),
            counted_behind_later_reap: RefCell::default(),
        })
    }

    /// `reportTaskReapFailure(report)`, with whether a later clean-up failed as well.
    pub fn report(&self, report: &TaskReapReport, later_failed: bool) {
        let (stage, code) = (report.stage.as_str(), report.code.as_str());
        if !self.reported.borrow_mut().insert(format!("{stage}:{code}")) {
            return;
        }
        let load_error = report
            .load_error
            .as_ref()
            .filter(|error| report.code == TaskReapFailure::ReaderLoad && !error.is_empty());
        let contexts = load_error.map(|error| {
            let error = sanitize_error_message(&redact_paths(error));
            (
                "task_reap".to_owned(),
                [("loadError".to_owned(), json!(error))].into(),
            )
        });

        let mut tags = Tags::new();
        tags.put("source", "task_reap");
        tags.put("stage", stage);
        tags.put("code", code);
        let more = [
            ("pass", report.pass.map(pass_word)),
            ("cause", report.cause.map(ToolFailureCause::as_str)),
            ("host_gap", report.host_gap.map(SchedulingGap::as_str)),
            ("retried", report.retried.then_some("yes")),
            ("caller", Some(report.caller.as_str())),
            ("later_reap", later_failed.then_some("failed")),
        ];
        for (name, word) in more {
            if let Some(word) = word {
                tags.put(name, word);
            }
        }
        let details = ReportDetails {
            tags,
            contexts: contexts.into_iter().collect(),
            fingerprint: Some(["task-reap", stage, code].map(str::to_owned).into()),
            // The user sees a Stop fail, and nothing of a clean-up.
            level: match report.stage {
                TaskReapStage::Stop => ReportLevel::Error,
                TaskReapStage::Reap => ReportLevel::Warning,
            },
        };
        let error = Caught::named("Error", &format!("Task leftover {stage} failed: {code}"));
        self.errors.report_handled_error(&error, details);
    }

    fn count(&self, props: &[(&str, &str)]) {
        let props: UmamiProps = props
            .iter()
            .map(|(name, value)| ((*name).to_owned(), PropValue::from(*value)))
            .collect();
        self.usage.track_event("app_error", Some(props));
    }

    /// `countTaskReapHostNotScheduled(stage, code)`
    fn count_host_not_scheduled(&self, stage: TaskReapStage, code: TaskReapFailure) {
        let (stage, code) = (stage.as_str(), code.as_str());
        tracing::warn!(
            "[TASK-REAP] {stage} ran out of time ({code}) while the OS did not run the pty host, so nothing is \
             reported."
        );
        if !self
            .counted_host_not_scheduled
            .borrow_mut()
            .insert(format!("{stage}:{code}"))
        {
            return;
        }
        self.count(&[
            ("source", "task_reap"),
            (
                "message",
                "A task leftover reap ran out of time while the OS did not run the pty host",
            ),
            ("reason", "reap_tool_timeout_host_not_scheduled"),
            ("stage", stage),
            ("code", code),
            ("platform", self.platform.as_str()),
        ]);
    }

    /// `countTaskReapFailureBehindLaterReap(report, outcome)`
    fn count_behind_later_reap(&self, report: &TaskReapReport, is_done: bool) {
        let (stage, code) = (report.stage.as_str(), report.code.as_str());
        let (came, message, reason) = if is_done {
            (
                "finished",
                "A task leftover reap failed and the later reap finished",
                "reap_failed_later_reap_done",
            )
        } else {
            (
                "did not run",
                "A task leftover reap failed and the later reap did not run",
                "reap_failed_later_reap_skipped",
            )
        };
        tracing::info!(
            "[TASK-REAP] a {stage} that failed ({code}) is not reported: the later reap {came}"
        );
        if !self
            .counted_behind_later_reap
            .borrow_mut()
            .insert(format!("{stage}:{code}:{came}"))
        {
            return;
        }
        self.count(&[
            ("source", "task_reap"),
            ("message", message),
            ("reason", reason),
            ("stage", stage),
            ("code", code),
            ("platform", self.platform.as_str()),
            ("caller", report.caller.as_str()),
        ]);
    }

    /// `settleHeldReport(report, outcome)`
    fn settle_held(&self, report: &TaskReapReport, outcome: LaterReapOutcome) {
        match outcome {
            LaterReapOutcome::Failed => self.report(report, true),
            LaterReapOutcome::NoneDue => self.report(report, false),
            LaterReapOutcome::Done => self.count_behind_later_reap(report, true),
            LaterReapOutcome::Skipped => self.count_behind_later_reap(report, false),
        }
    }

    /// `reportOrHoldTaskReapFailure(report, hold)`
    pub fn report_or_hold(&self, report: TaskReapReport, hold: Option<&TaskReapReportHold>) {
        match hold {
            Some(hold) => hold.hold(report),
            None => self.report(&report, false),
        }
    }

    /// `settleTaskReapFailure(failure)`
    pub async fn settle(&self, failure: TaskReapFailureToSettle) -> TaskReapFailureSettlement {
        let is_late = failure.ran_out_of_time();
        if is_late && failure.may_ask_for_retry() && !self.errors.is_shutting_down() {
            return TaskReapFailureSettlement::Retry;
        }
        let host_gap = if is_late {
            Some(settled_host_gap(&self.main, &self.host_gap, Some(failure.host_gap_mark)).await)
        } else {
            None
        };
        if host_gap == Some(SchedulingGap::Yes) {
            self.count_host_not_scheduled(failure.report.stage, failure.report.code);
            return TaskReapFailureSettlement::Counted;
        }
        let report = TaskReapReport {
            host_gap,
            ..failure.report
        };
        self.report_or_hold(report, failure.hold.as_deref());
        TaskReapFailureSettlement::Reported
    }
}

/// `TaskReapReportHold`: failures that are only worth a report when the clean-up after them fails too.
pub struct TaskReapReportHold {
    reporter: Rc<TaskReapReporter>,
    outcome: Cell<Option<LaterReapOutcome>>,
    held: RefCell<Vec<TaskReapReport>>,
}

impl TaskReapReportHold {
    #[must_use]
    pub fn new(reporter: Rc<TaskReapReporter>) -> Rc<Self> {
        Rc::new(Self {
            reporter,
            outcome: Cell::default(),
            held: RefCell::default(),
        })
    }

    pub fn hold(&self, report: TaskReapReport) {
        match self.outcome.get() {
            None => self.held.borrow_mut().push(report),
            Some(outcome) => self.reporter.settle_held(&report, outcome),
        }
    }

    /// Only the first outcome counts.
    pub fn settle(&self, outcome: LaterReapOutcome) {
        if self.outcome.get().is_some() {
            return;
        }
        self.outcome.set(Some(outcome));
        for report in self.held.take() {
            self.reporter.settle_held(&report, outcome);
        }
    }
}

#[cfg(test)]
mod tests {
    use kangentic_pty_output::process_tag::reap::ReapFailureCode;

    use super::TaskReapFailure;

    #[test]
    fn a_report_names_the_part_of_the_clean_up_that_failed() {
        let cases = [
            (ReapFailureCode::ReaderLoad, "reader_load"),
            (ReapFailureCode::EmptyScan, "empty_scan"),
            (ReapFailureCode::ProcessList, "process_list"),
            (ReapFailureCode::WindowList, "window_list"),
            (ReapFailureCode::ConnectionList, "connection_list"),
            (ReapFailureCode::ReapError, "reap_error"),
        ];
        for (code, word) in cases {
            assert_eq!(TaskReapFailure::from(code).as_str(), word);
        }
    }
}
