//! `auto-command-outcome.ts`: writes down what became of the message a column sent, and tells the user when it
//! matters.

use std::fmt;
use std::rc::Rc;

use kangentic_shared_domain::js;
use kangentic_shared_types::{AutoCommandResultNotice, AutoCommandState};
use kangentic_transition_engine::messages::terminal_submit_scheduler::{
    InjectionReport, ReportOutcome,
};

use crate::app::{Failure, HANDLER_STEP, MainWindow, Reports};
use crate::projects::project_repos::ProjectRepos;

/// The task a message was for.
#[derive(Debug, Clone, Copy)]
pub struct MessagedTask<'a> {
    /// `None` is the project that is open.
    pub project_id: Option<&'a str>,
    pub id: &'a str,
    pub title: &'a str,
}

#[derive(Clone)]
pub struct AutoCommandOutcomes {
    pub repos: ProjectRepos,
    pub window: Rc<dyn MainWindow>,
    pub reports: Rc<dyn Reports>,
}

const fn state_of(report: &InjectionReport) -> AutoCommandState {
    if report.escalated {
        return AutoCommandState::Escalated;
    }
    match report.outcome {
        ReportOutcome::Confirmed => AutoCommandState::Confirmed,
        ReportOutcome::Unconfirmed => AutoCommandState::Unconfirmed,
        ReportOutcome::Failed => AutoCommandState::Failed,
        ReportOutcome::Cancelled => AutoCommandState::Cancelled,
    }
}

fn given(text: Option<&String>) -> Option<String> {
    text.filter(|text| !text.is_empty()).cloned()
}

fn is_worth_a_notice(state: AutoCommandState, report: &InjectionReport) -> bool {
    match state {
        AutoCommandState::Failed | AutoCommandState::Escalated => true,
        _ if given(report.discarded_draft.as_ref()).is_some() => true,
        AutoCommandState::Cancelled | AutoCommandState::Unconfirmed => false,
        _ => report.interrupted_turn,
    }
}

impl AutoCommandOutcomes {
    /// `reportAutoCommandOutcome`
    ///
    /// # Errors
    /// When the page is gone.
    pub fn report(&self, task: MessagedTask<'_>, report: &InjectionReport) -> Result<(), Failure> {
        let state = state_of(report);
        let command = report.commands.join(" | ");
        let repos = match self.repos.meant(task.project_id) {
            Some(project_id) => self.repos.kept(&project_id),
            None => self.repos.of(None),
        };
        let recorded = repos.and_then(|repos| {
            let error = report.reason.as_deref();
            Ok(repos
                .tasks()
                .record_auto_command_outcome(task.id, state, &command, error)?)
        });
        if let Err(error) = recorded {
            let tags = [("area", "spawn"), ("step", "auto_command_record")];
            self.reports.report(HANDLER_STEP, &*error, &tags, &[]);
            tracing::error!(
                "[auto-command] Failed to record outcome for task {}: {error}",
                js::first_units(task.id, 8)
            );
        }
        if !is_worth_a_notice(state, report) || self.window.is_destroyed() {
            return Ok(());
        }
        let project_id = task.project_id.map(str::to_owned);
        self.window.auto_command_result(&AutoCommandResultNotice {
            task_id: task.id.to_owned(),
            task_title: task.title.to_owned(),
            project_id: project_id.or_else(|| self.repos.open.id()),
            state: state.into(),
            command,
            reason: given(report.reason.as_ref()),
            discarded_draft: given(report.discarded_draft.as_ref()),
            interrupted_turn: report.interrupted_turn,
            escalated: report.escalated,
        })
    }
}

impl fmt::Debug for AutoCommandOutcomes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AutoCommandOutcomes")
            .finish_non_exhaustive()
    }
}
