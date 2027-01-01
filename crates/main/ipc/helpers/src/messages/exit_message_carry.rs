//! `exit-message-carry.ts`: the message of a "leaves" automation whose agent is restarted by the move. It goes to
//! the agent that comes next.

use std::fmt;
use std::rc::Rc;

use kangentic_agent_commands::MOVE_MESSAGE_MAX_CHARS;
use kangentic_automations::held_messages::{HeldMessages, HoldOutcome, HoldTaskMessage};
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_shared_domain::js;
use kangentic_transition_engine::messages::injection_plan::InjectionRestartReason;

use crate::app::{Failure, Reports};
use crate::projects::project_repos::ProjectRepos;

/// The source of `exitMessageCarryReporter`.
const EXIT_MESSAGE_CARRY: &str = "exit_message_carry";

/// `CarryingFate`: what a move does to the agent, when a message has to wait for the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CarryingFate {
    Restart(InjectionRestartReason),
    /// The column is full, so the agent waits.
    Yield,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CarriedExitMessage {
    pub message: String,
    /// The run of the automation, which says what became of the message.
    pub run_id: String,
}

fn carried_detail(fate: CarryingFate, column_name: &str) -> String {
    let change = match fate {
        CarryingFate::Yield => {
            return format!(
                "Held: {column_name} is full, so the agent waits there, and the message goes in its resume prompt."
            );
        }
        CarryingFate::Restart(InjectionRestartReason::Model) => "model",
        CarryingFate::Restart(InjectionRestartReason::Effort) => "effort",
        CarryingFate::Restart(InjectionRestartReason::PlanMode) => "permission mode",
    };
    format!(
        "Held: moving to {column_name} restarts the agent to change its {change}, so the message goes in its \
         resume prompt."
    )
}

/// `carryExitMessage`: keeps the message, and says so for its run.
///
/// # Errors
/// When the message is too long to be held.
pub fn carry_exit_message(
    carried: &mut Vec<CarriedExitMessage>,
    message: CarriedExitMessage,
    fate: CarryingFate,
    column_name: &str,
) -> Result<String, RefusalError> {
    let length = js::length(&message.message);
    if length > MOVE_MESSAGE_MAX_CHARS {
        return Err(RefusalError::new(format!(
            "Not delivered: moving to {column_name} restarts the agent, and a message carried to its resume can be \
             at most {MOVE_MESSAGE_MAX_CHARS} characters. This one is {length}."
        )));
    }
    carried.push(message);
    Ok(carried_detail(fate, column_name))
}

/// The messages that wait for a task's next agent.
pub trait MessageHolder {
    /// `holdTaskMessage`
    ///
    /// # Errors
    /// When the board cannot be read or written.
    fn hold(&self, message: &HoldTaskMessage) -> Result<HoldOutcome, Failure>;
}

impl MessageHolder for Rc<HeldMessages> {
    fn hold(&self, message: &HoldTaskMessage) -> Result<HoldOutcome, Failure> {
        HeldMessages::hold(self, message, None)
    }
}

/// Where a move's agent was when its messages are held.
#[derive(Debug, Clone, Copy)]
pub struct CarriedTo<'a> {
    pub project_id: &'a str,
    pub task_id: &'a str,
    pub column_name: &'a str,
    /// The old agent may still run.
    pub restart_failed: bool,
}

pub struct CarriedExitMessages {
    pub holder: Rc<dyn MessageHolder>,
    pub repos: ProjectRepos,
    pub reports: Rc<dyn Reports>,
}

impl CarriedExitMessages {
    /// `holdCarriedExitMessages`. No message is left in `carried`.
    pub fn hold(&self, carried: &mut Vec<CarriedExitMessage>, to: CarriedTo<'_>) {
        let task = js::first_units(to.task_id, 8);
        let column = to.column_name;
        for CarriedExitMessage { message, run_id } in std::mem::take(carried) {
            let Some(failure) = self.hold_one(message, to) else {
                if to.restart_failed {
                    tracing::warn!(
                        "[TASK_MOVE] The restart of task {task} did not finish; its exit message is held for the \
                         task's agent"
                    );
                    let detail = format!(
                        "Held: the restart for {column} did not finish, so the message goes to the agent still \
                         running after its turn, or else to the task's next agent."
                    );
                    self.rewrite_detail(to, &run_id, &detail);
                } else {
                    tracing::info!(
                        "[TASK_MOVE] Held an exit message for the restarted agent of task {task}"
                    );
                }
                continue;
            };
            tracing::warn!(
                "[TASK_MOVE] An exit message for the restarted agent of task {task} could not be held: {failure}"
            );
            let detail = if to.restart_failed {
                format!(
                    "Not delivered: the restart for {column} did not finish, and the message could not be held: \
                     {failure}"
                )
            } else {
                format!(
                    "Not delivered: moving to {column} restarted the agent, and the message could not be held for \
                     it: {failure}"
                )
            };
            self.rewrite_detail(to, &run_id, &detail);
        }
    }

    /// Why it was not held.
    fn hold_one(&self, message: String, to: CarriedTo<'_>) -> Option<String> {
        let held = self.holder.hold(&HoldTaskMessage {
            project_id: to.project_id.to_owned(),
            task_id: to.task_id.to_owned(),
            message,
            ..HoldTaskMessage::default()
        });
        match held {
            Ok(HoldOutcome::Held { .. }) => None,
            Ok(HoldOutcome::Refused { error }) => Some(error),
            Err(error) => {
                self.reports
                    .report(EXIT_MESSAGE_CARRY, &*error, &[("stage", "hold")], &[]);
                Some(error.to_string())
            }
        }
    }

    fn rewrite_detail(&self, to: CarriedTo<'_>, run_id: &str, detail: &str) {
        let rewritten = self
            .repos
            .of(Some(to.project_id))
            .and_then(|repos| Ok(repos.automation_runs().update_detail(run_id, detail)?));
        if let Err(error) = rewritten {
            self.reports
                .report(EXIT_MESSAGE_CARRY, &*error, &[("stage", "record")], &[]);
            tracing::error!(
                "[TASK_MOVE] Could not record what became of an exit message for task {}: {error}",
                js::first_units(to.task_id, 8)
            );
        }
    }
}

impl fmt::Debug for CarriedExitMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CarriedExitMessages")
            .finish_non_exhaustive()
    }
}
