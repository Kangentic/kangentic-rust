//! `sent-message-runs.ts`: a run that says "Sent" is put right when the message never arrives.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use indexmap::IndexMap;
use kangentic_db_repositories::{AutomationRunRepository, RunRevisionResult};
use kangentic_shared_types::AutomationRunStatus;

use crate::app::{Failure, InjectionOutcome, InjectionReport, Reports};

pub const SUPERSEDED_BEFORE_SENT: &str = "The move was superseded before the message was sent.";
pub const SUPERSEDED_WHILE_SENDING: &str =
    "The move was superseded while the message was being sent.";
const FAILED_FALLBACK: &str = "The message could not be delivered.";
const PARKED_REVISION_CAP: usize = 50;
const SOURCE: &str = "sent_message_run";

/// What a run says once its message did not arrive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRevision {
    pub status: AutomationRunStatus,
    pub detail: String,
}

/// `sentRunRevision`. `None` for a message that arrived.
#[must_use]
pub fn sent_run_revision(report: &InjectionReport) -> Option<RunRevision> {
    let (status, detail) = match report.outcome {
        InjectionOutcome::Cancelled | InjectionOutcome::Aborted => {
            let detail = if report.may_have_reached_agent {
                SUPERSEDED_WHILE_SENDING
            } else {
                SUPERSEDED_BEFORE_SENT
            };
            (AutomationRunStatus::Interrupted, detail)
        }
        InjectionOutcome::Failed => {
            let reason = report.reason.as_deref();
            (
                AutomationRunStatus::Failed,
                reason.unwrap_or(FAILED_FALLBACK),
            )
        }
        InjectionOutcome::Confirmed | InjectionOutcome::Unconfirmed => return None,
    };
    Some(RunRevision {
        status,
        detail: detail.to_owned(),
    })
}

/// The revisions of runs that are not written down yet.
pub struct SentMessageRuns {
    parked: RefCell<IndexMap<String, RunRevision>>,
    reports: Rc<dyn Reports>,
}

/// Hears what came of a message.
pub type OnOutcome = Box<dyn Fn(&InjectionReport)>;

impl SentMessageRuns {
    #[must_use]
    pub fn new(reports: Rc<dyn Reports>) -> Self {
        Self {
            parked: RefCell::default(),
            reports,
        }
    }

    /// `reviseSentRun`
    pub fn revise(
        &self,
        runs: &AutomationRunRepository<'_>,
        run_id: &str,
        report: &InjectionReport,
    ) {
        if let Some(revision) = sent_run_revision(report) {
            self.write(runs, run_id, revision);
        }
    }

    fn write(&self, runs: &AutomationRunRepository<'_>, run_id: &str, revision: RunRevision) {
        match runs.revise_outcome(run_id, revision.status, &revision.detail) {
            Ok(RunRevisionResult::NotFinished) => {}
            Ok(_) => return,
            Err(error) => {
                self.reports
                    .report(SOURCE, &error, &[("stage", "revise")], &[]);
                return;
            }
        }
        // It waits for the run to be finished. The oldest makes room.
        let mut parked = self.parked.borrow_mut();
        parked.shift_remove(run_id);
        parked.insert(run_id.to_owned(), revision);
        if parked.len() > PARKED_REVISION_CAP {
            parked.shift_remove_index(0);
        }
    }

    /// `applyParkedRevision`: for whoever finished the run.
    pub fn apply_parked(&self, runs: &AutomationRunRepository<'_>, run_id: &str) {
        let Some(revision) = self.parked.borrow_mut().shift_remove(run_id) else {
            return;
        };
        if let Err(error) = runs.revise_outcome(run_id, revision.status, &revision.detail) {
            self.reports
                .report(SOURCE, &error, &[("stage", "apply_parked")], &[]);
        }
    }

    /// `revisingSentRun`: `on_outcome`, with the run put right first. `with_runs` lends the runs of the project,
    /// or says why it cannot.
    #[must_use]
    pub fn revising(
        self: &Rc<Self>,
        with_runs: WithRuns,
        run_id: Option<String>,
        on_outcome: OnOutcome,
    ) -> OnOutcome {
        let Some(run_id) = run_id else {
            return on_outcome;
        };
        let sent = self.clone();
        Box::new(move |report| {
            if let Some(revision) = sent_run_revision(report) {
                let read = with_runs(&mut |runs| sent.write(runs, &run_id, revision.clone()));
                if let Err(error) = read {
                    sent.reports
                        .report(SOURCE, &*error, &[("stage", "read_runs")], &[]);
                }
            }
            on_outcome(report);
        })
    }
}

/// Lends the runs of a project to its argument, once.
pub type WithRuns =
    Box<dyn Fn(&mut dyn FnMut(&AutomationRunRepository<'_>)) -> Result<(), Failure>>;

impl fmt::Debug for SentMessageRuns {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SentMessageRuns")
            .field("parked", &self.parked.borrow().len())
            .finish_non_exhaustive()
    }
}
