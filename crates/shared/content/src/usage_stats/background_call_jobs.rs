//! `src/shared/usage-stats/background-call-jobs.ts`: what Kangentic asks an agent in the background.
//!
//! `isBackgroundCallJob` is `text.parse::<BackgroundCallJob>()`.

use kangentic_i18n::{Message, msg};
use kangentic_shared_types::BackgroundCallJob;

/// Every job, in the order the screens list them.
pub const BACKGROUND_CALL_JOBS: &[BackgroundCallJob] = BackgroundCallJob::ALL;

#[must_use]
pub const fn background_call_job_label(job: BackgroundCallJob) -> Message {
    match job {
        BackgroundCallJob::ConditionCheck => msg!("Condition checks"),
        BackgroundCallJob::WorkflowStep => msg!("Workflow steps"),
        BackgroundCallJob::TaskSummary => msg!("Task summaries"),
        BackgroundCallJob::TaskTitle => msg!("Task titles"),
        BackgroundCallJob::TerminalName => msg!("Terminal names"),
        BackgroundCallJob::GitDraft => msg!("Git drafts"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn labels_every_job() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "background-call-jobs") {
            let labelled: Vec<_> = BACKGROUND_CALL_JOBS
                .iter()
                .map(|job| {
                    let label = background_call_job_label(*job);
                    (job, label.id(), label.english())
                })
                .collect();
            case.assert_returns(&labelled);
        }
    }

    #[test]
    fn knows_a_job() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "is-background-call-job") {
            let job = case.argument::<String>(0).parse::<BackgroundCallJob>();
            case.assert_returns(&job.is_ok());
        }
    }
}
