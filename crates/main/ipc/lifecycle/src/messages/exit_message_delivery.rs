//! `exit-message-delivery.ts`: types the message of a "leaves" automation, and waits until the agent has it.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_automations::AbortSignal;
use kangentic_automations::turn_end::turn_app::AgentMessage;
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_pty_lifecycle::terminal_submit::{InjectionCommand, InjectionVerifyMode};
use kangentic_transition_engine::messages::terminal_submit_scheduler::{
    InjectionReport, ReportOutcome, ScheduleKeystrokesOptions, TerminalSubmitScheduler,
};
use tokio::sync::oneshot;

use crate::app::Failure;

/// `EXIT_BUDGET_ABORT_REASON`
pub const EXIT_BUDGET_ABORT_REASON: &str =
    "The message was not delivered before the exit budget ran out.";

/// Makes a `KeysReachedPermissionPromptError`.
pub type PermissionPromptReached = Rc<dyn Fn() -> Failure>;

pub struct ExitMessages {
    pub scheduler: Rc<TerminalSubmitScheduler>,
    pub permission_prompt_reached: PermissionPromptReached,
}

type Settled = Result<(), Failure>;

/// The first answer counts.
#[derive(Clone)]
struct Settle(Rc<RefCell<Option<oneshot::Sender<Settled>>>>);

impl Settle {
    fn with(&self, settled: Settled) {
        if let Some(waiting) = self.0.take() {
            // Nobody waits any more for an answer that was let go of.
            let _ = waiting.send(settled);
        }
    }
}

fn delivered(report: InjectionReport, permission_prompt_reached: &dyn Fn() -> Failure) -> Settled {
    if report.reached_permission_prompt {
        return Err(permission_prompt_reached());
    }
    let outcome = match report.outcome {
        ReportOutcome::Confirmed | ReportOutcome::Unconfirmed => return Ok(()),
        ReportOutcome::Failed => "failed",
        ReportOutcome::Cancelled => "cancelled",
    };
    let reason = report
        .reason
        .unwrap_or_else(|| format!("The message was {outcome}."));
    Err(RefusalError::new(reason).into())
}

/// `deliverExitMessage` with the scheduler as a function.
pub(crate) fn deliver_through(
    schedule: impl FnOnce(&AgentMessage, &[InjectionCommand], ScheduleKeystrokesOptions),
    message: &AgentMessage,
    signal: &AbortSignal,
    abort_reason: Option<&str>,
    permission_prompt_reached: PermissionPromptReached,
) -> LocalBoxFuture<'static, Settled> {
    let (settle, settled) = oneshot::channel();
    let settle = Settle(Rc::new(RefCell::new(Some(settle))));
    let abort_reason = abort_reason.unwrap_or(EXIT_BUDGET_ABORT_REASON).to_owned();
    let aborted = settle.clone();
    // As in the original, a signal that was aborted before is not heard.
    let listener =
        signal.on_abort(move || aborted.with(Err(RefusalError::new(abort_reason).into())));
    let command = InjectionCommand {
        text: message.message.clone(),
        verify: InjectionVerifyMode::Submitted,
        escalatable: None,
    };
    let options = ScheduleKeystrokesOptions {
        mode: Some(message.mode),
        verifier: message.verifier.clone(),
        on_outcome: Some(Rc::new(move |report| {
            settle.with(delivered(report, &*permission_prompt_reached));
        })),
        ..ScheduleKeystrokesOptions::default()
    };
    schedule(message, &[command], options);
    Box::pin(async move {
        let answer = settled.await;
        drop(listener);
        match answer {
            Ok(settled) => settled,
            // The scheduler let go of the message without a word, which leaves the original's promise open.
            Err(_) => std::future::pending().await,
        }
    })
}

impl ExitMessages {
    /// `deliverExitMessage`. It is typed whether or not anybody waits. Without an `abort_reason` it is
    /// [`EXIT_BUDGET_ABORT_REASON`].
    ///
    /// # Errors
    /// Why the agent did not get it.
    #[must_use]
    pub fn deliver(
        &self,
        message: &AgentMessage,
        signal: &AbortSignal,
        abort_reason: Option<&str>,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let schedule = |message: &AgentMessage, commands: &[InjectionCommand], options| {
            let (task, session) = (&message.task_id, &message.session_id);
            self.scheduler
                .schedule_keystrokes(task, session, commands, options);
        };
        let reached = self.permission_prompt_reached.clone();
        deliver_through(schedule, message, signal, abort_reason, reached)
    }
}

impl fmt::Debug for ExitMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExitMessages")
            .finish_non_exhaustive()
    }
}
