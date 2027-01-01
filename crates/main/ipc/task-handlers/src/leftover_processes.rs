//! `leftover-processes.ts`: the list of what a finished task left running, and its Stop.

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use indexmap::{IndexMap, IndexSet};
use kangentic_analytics::analytics::umami::{PropValue, UmamiProps};
use kangentic_analytics::analytics::usage::UsageEvents;
use kangentic_git_worktrees::removal::worktree_removal::WorktreeRemovalCaller;
use kangentic_ipc_task_lifecycle::cleanup::leftover_process_reports::{
    LeftoverProcessReports, RETAINED_PROCESS_IDS, ReportedIdentity,
};
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::{DoneRetry, TaskCleanup};
use kangentic_pty_output::process_tag::scan::ProcessIdentity;
use kangentic_shared_types::{
    LeftoverProcessOutcome, LeftoverProcessReport, LeftoverStopOutcome, LeftoverStopSettled, Number,
};
use serde_json::Value;

use crate::app::Background;

/// At most this many ids for one look.
pub const MAX_CHECKED_PROCESSES: usize = RETAINED_PROCESS_IDS;

/// `leftoverReportCounts`: what the `leftover_processes` event of the usage statistics says of a report.
#[must_use]
pub fn leftover_report_counts(report: &LeftoverProcessReport) -> UmamiProps {
    let count = |outcome: LeftoverProcessOutcome| {
        let processes = report.processes.iter();
        let count = processes
            .filter(|process| process.outcome == outcome)
            .count();
        PropValue::Number(Number::from(u32::try_from(count).unwrap_or(u32::MAX)))
    };
    IndexMap::from([
        ("stopped".to_owned(), count(LeftoverProcessOutcome::Stopped)),
        ("kept".to_owned(), count(LeftoverProcessOutcome::Kept)),
        ("failed".to_owned(), count(LeftoverProcessOutcome::Failed)),
        (
            "stoppingEnabled".to_owned(),
            PropValue::Boolean(report.stopping_enabled),
        ),
    ])
}

/// Told how a Stop ended that took longer than its answer.
pub type OnLateOutcome = Box<dyn FnOnce(LeftoverStopOutcome)>;

/// What `sessionManager` does with a process that a report names. None of it fails: what goes wrong is an answer.
pub trait ReportedProcesses {
    /// `stopReportedProcess`
    fn stop(
        &self,
        process: &ProcessIdentity,
        on_late: OnLateOutcome,
    ) -> LocalBoxFuture<'static, LeftoverStopOutcome>;

    /// `checkReportedProcesses`: for each whether it runs, or `None` when that could not be read.
    fn check(&self, processes: Vec<ProcessIdentity>) -> LocalBoxFuture<'static, Vec<Option<bool>>>;
}

/// `retryDoneWorktreeRemoval`
pub trait DoneWorktreeRemovals {
    fn retry(
        &self,
        project_path: Option<String>,
        task_id: String,
        caller: WorktreeRemovalCaller,
    ) -> LocalBoxFuture<'static, ()>;
}

impl DoneWorktreeRemovals for TaskCleanup {
    fn retry(
        &self,
        project_path: Option<String>,
        task_id: String,
        caller: WorktreeRemovalCaller,
    ) -> LocalBoxFuture<'static, ()> {
        let cleanup = self.clone();
        Box::pin(async move {
            cleanup
                .retry_done_worktree_removal(
                    project_path.as_deref(),
                    &task_id,
                    DoneRetry::of(caller),
                )
                .await;
        })
    }
}

pub struct LeftoverProcessParts {
    pub reports: Rc<LeftoverProcessReports>,
    pub processes: Rc<dyn ReportedProcesses>,
    pub removals: Rc<dyn DoneWorktreeRemovals>,
    /// Sends `IPC.LEFTOVER_PROCESSES_STOP_SETTLED` to the main window.
    pub settled: Rc<dyn Fn(&LeftoverStopSettled)>,
    pub usage: Arc<dyn UsageEvents>,
    pub background: Rc<dyn Background>,
}

/// Has a worktree removed that a process may have held.
#[derive(Clone)]
struct Removals {
    removals: Rc<dyn DoneWorktreeRemovals>,
    background: Rc<dyn Background>,
}

impl Removals {
    fn retry(&self, identity: &ReportedIdentity, caller: WorktreeRemovalCaller) {
        let (project_path, task_id) = (identity.project_path.clone(), identity.task_id.clone());
        self.background
            .spawn(self.removals.retry(project_path, task_id, caller));
    }

    fn retry_once_gone(&self, identity: &ReportedIdentity, outcome: LeftoverStopOutcome) {
        if outcome != LeftoverStopOutcome::Failed {
            self.retry(identity, WorktreeRemovalCaller::DoneRetryStop);
        }
    }
}

/// `registerLeftoverProcessHandlers`
pub struct LeftoverProcessMessages {
    reports: Rc<LeftoverProcessReports>,
    processes: Rc<dyn ReportedProcesses>,
    removals: Removals,
    settled: Rc<dyn Fn(&LeftoverStopSettled)>,
}

impl LeftoverProcessMessages {
    /// From here on each report is counted.
    #[must_use]
    pub fn new(parts: LeftoverProcessParts) -> Self {
        let usage = parts.usage;
        parts
            .reports
            .set_report_listener(Some(Rc::new(move |report| {
                usage.track_event("leftover_processes", Some(leftover_report_counts(report)));
            })));
        Self {
            reports: parts.reports,
            processes: parts.processes,
            removals: Removals {
                removals: parts.removals,
                background: parts.background,
            },
            settled: parts.settled,
        }
    }

    /// `IPC.LEFTOVER_PROCESSES_STOP`. An id that no report has given reads as ended, and so does what is no id.
    pub async fn stop(&self, process_id: &Value) -> LeftoverStopOutcome {
        let asked = process_id.as_str();
        let Some((process_id, identity)) =
            asked.and_then(|id| Some((id, self.reports.resolve(id)?)))
        else {
            return LeftoverStopOutcome::Ended;
        };
        let on_late: OnLateOutcome = {
            let (settled, removals) = (self.settled.clone(), self.removals.clone());
            let (process_id, identity) = (process_id.to_owned(), identity.clone());
            Box::new(move |outcome| {
                settled(&LeftoverStopSettled {
                    process_id,
                    outcome,
                });
                removals.retry_once_gone(&identity, outcome);
            })
        };
        let outcome = self.processes.stop(&identity.process, on_late).await;
        self.removals.retry_once_gone(&identity, outcome);
        outcome
    }

    /// `IPC.LEFTOVER_PROCESSES_CHECK`: which of these have ended. What is no id is left out.
    pub async fn check(&self, process_ids: &Value) -> Vec<String> {
        let asked = process_ids.as_array().map_or(&[][..], Vec::as_slice);
        let asked = asked.iter().take(MAX_CHECKED_PROCESSES);
        let asked: IndexSet<&str> = asked.filter_map(Value::as_str).collect();
        let known: Vec<(String, ReportedIdentity)> = asked
            .into_iter()
            .filter_map(|process_id| {
                Some((process_id.to_owned(), self.reports.resolve(process_id)?))
            })
            .collect();
        if known.is_empty() {
            return Vec::new();
        }
        let processes = known.iter().map(|(_, identity)| identity.process.clone());
        let answers = self.processes.check(processes.collect()).await;
        let mut retried = IndexSet::new();
        let mut ended = Vec::new();
        for ((process_id, identity), answer) in known.into_iter().zip(answers) {
            if answer != Some(false) {
                continue;
            }
            if retried.insert((identity.project_path.clone(), identity.task_id.clone())) {
                self.removals
                    .retry(&identity, WorktreeRemovalCaller::DoneRetryRecheck);
            }
            ended.push(process_id);
        }
        ended
    }
}

impl fmt::Debug for LeftoverProcessMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LeftoverProcessMessages")
            .finish_non_exhaustive()
    }
}
