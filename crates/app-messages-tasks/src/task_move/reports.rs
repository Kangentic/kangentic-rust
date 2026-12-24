//! The two reports of a message, one as the other. The runs of automations read less of it than a card shows.

use kangentic_automations::app::{InjectionOutcome, InjectionReport as SentReport};
use kangentic_transitions::terminal_submit_scheduler::{InjectionReport, ReportOutcome};

/// What the paste of a message reports.
#[must_use]
pub fn report_of_paste(task_id: &str, message: &str, sent: &SentReport) -> InjectionReport {
    let outcome = match sent.outcome {
        InjectionOutcome::Confirmed => ReportOutcome::Confirmed,
        InjectionOutcome::Unconfirmed => ReportOutcome::Unconfirmed,
        InjectionOutcome::Failed => ReportOutcome::Failed,
        InjectionOutcome::Aborted | InjectionOutcome::Cancelled => ReportOutcome::Cancelled,
    };
    let commands = vec![message.to_owned()];
    let was_pasted = outcome == ReportOutcome::Unconfirmed;
    InjectionReport {
        task_id: task_id.to_owned(),
        session_id: sent.session_id.clone(),
        unconfirmed_commands: if was_pasted { Vec::new() } else { commands.clone() },
        commands,
        outcome,
        discarded_draft: None,
        interrupted_turn: false,
        escalated: false,
        reason: sent.reason.clone(),
        text_reached_agent: sent.may_have_reached_agent,
        reached_permission_prompt: false,
    }
}

/// As much of a report as the runs of automations read.
#[must_use]
pub fn sent_report(report: &InjectionReport) -> SentReport {
    SentReport {
        session_id: report.session_id.clone(),
        outcome: match report.outcome {
            ReportOutcome::Confirmed => InjectionOutcome::Confirmed,
            ReportOutcome::Unconfirmed => InjectionOutcome::Unconfirmed,
            ReportOutcome::Failed => InjectionOutcome::Failed,
            ReportOutcome::Cancelled => InjectionOutcome::Cancelled,
        },
        reason: report.reason.clone(),
        may_have_reached_agent: report.text_reached_agent,
    }
}
