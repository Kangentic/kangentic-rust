//! Hands a message about a pull request or a failed git action to the agent that can act on it: the ends of
//! `failure-delivery.ts` and `failed-checks-delivery.ts`. It lives on the thread of the agents.

use std::rc::Rc;
use std::sync::Arc;

use kangentic_analytics::analytics::caught::Caught;
use kangentic_automations::app::{
    ErrorFacts, Failure, InjectionOutcome, InjectionReport, PasteErrors,
};
use kangentic_automations::held_messages::{
    HeldMessages, HoldOutcome, HoldTaskMessage, TaskSendTarget, task_send_target,
};
use kangentic_automations::turn_end::turn_app::{AgentSessions, PasteOptions, TerminalPaste};
use kangentic_automations::turn_end::{AgentMessages, BackgroundPaste, PasteSource};
use kangentic_pty_lifecycle::terminal_submit::CommandVerifier;
use kangentic_shared_types::{
    ChangesCommentResultOutcome, PrChecksSendResult, PrChecksSendResultOutcome,
};
use kangentic_workflows::agent::agent_app::Background;

use crate::git_actions::action_target::{GitActionError, refused};
use crate::git_actions::actions::GitActionsReporter;
use crate::linking::{PrLinks, short};

/// How long a terminal may take to be ready for a paste.
const CLEARANCE_TIMEOUT_MS: f64 = 30_000.0;

/// `agentRegistry.get(agentName)?.getSubmissionVerifier?.('paste')`
pub type PasteVerifierOf = Rc<dyn Fn(&str) -> Option<CommandVerifier>>;

/// The parts of the app that a message goes through.
#[derive(Clone)]
pub struct AgentDelivery {
    /// Pastes to the agents of tasks, once they take one.
    pub messages: Rc<AgentMessages>,
    /// What waits for a task's next agent.
    pub held: Rc<HeldMessages>,
    /// The sessions.
    pub sessions: Rc<dyn AgentSessions>,
    /// Pastes at once.
    pub terminal: Rc<dyn TerminalPaste>,
    /// Tells whether an agent took a paste, by the agent's name.
    pub paste_verifier_of: PasteVerifierOf,
    /// What a paste that failed says.
    pub paste_errors: Rc<dyn PasteErrors>,
    /// Runs what nobody waits for.
    pub background: Rc<dyn Background>,
    /// What a report says of an error of the terminal.
    pub error_facts: Rc<dyn ErrorFacts>,
}

impl AgentDelivery {
    fn verifier_of(&self, session_id: &str) -> Option<CommandVerifier> {
        let agent = self.sessions.agent_name(session_id);
        let agent = agent.filter(|agent| !agent.is_empty())?;
        (self.paste_verifier_of)(&agent)
    }

    fn hold_for(&self, project_id: &str, task_id: &str, message: &str) -> Result<bool, Failure> {
        let message = HoldTaskMessage {
            project_id: project_id.to_owned(),
            task_id: task_id.to_owned(),
            message: message.to_owned(),
            ..HoldTaskMessage::default()
        };
        let outcome = self.held.hold(&message, None)?;
        Ok(matches!(outcome, HoldOutcome::Held { .. }))
    }

    /// `holdTaskMessage(context, { projectId, taskId, message })`: keeps it for the task's next agent. False when
    /// the task cannot hold it.
    pub(crate) fn hold(
        &self,
        project_id: &str,
        task_id: &str,
        message: &str,
    ) -> Result<bool, GitActionError> {
        let held = self.hold_for(project_id, task_id, message);
        held.map_err(GitActionError::of_agents)
    }

    /// Pastes it to the agent of a task when that takes one, and holds it when it never got there.
    pub(crate) fn paste_in_background(
        &self,
        project_id: &str,
        task_id: &str,
        session_id: &str,
        message: &str,
    ) {
        let delivery = self.clone();
        let [project, task, text] = [project_id, task_id, message].map(str::to_owned);
        let on_outcome = move |report: &InjectionReport| {
            if never_arrived(report)
                && let Err(error) = delivery.hold_for(&project, &task, &text)
            {
                let task = short(&task);
                tracing::error!("[agent-message] Outcome handler threw for task {task}: {error}");
            }
        };
        self.messages.paste_in_background(BackgroundPaste {
            task_id: task_id.to_owned(),
            session_id: session_id.to_owned(),
            message: message.to_owned(),
            on_outcome: Box::new(on_outcome),
            accept_held: true,
            into_running_turn: false,
            source: PasteSource::Automation,
            on_entered: None,
        });
    }

    /// Pastes it to the agent of a terminal, and tells `reporter` when that fails.
    pub(crate) fn submit_in_background(
        &self,
        reporter: &Arc<GitActionsReporter>,
        session_id: &str,
        message: &str,
    ) {
        let options = PasteOptions {
            source: "git-action".to_owned(),
            automated: true,
            bracketed: true,
            clearance_timeout_ms: Some(CLEARANCE_TIMEOUT_MS),
            verifier: self.verifier_of(session_id),
            ..PasteOptions::default()
        };
        let pasting = self.terminal.submit(session_id, message, options);
        let (reporter, facts) = (Arc::clone(reporter), Rc::clone(&self.error_facts));
        self.background.spawn(Box::pin(async move {
            if let Err(error) = pasting.await {
                let known = error.downcast_ref::<Caught>().cloned();
                let caught = known.unwrap_or_else(|| facts.caught(&*error));
                reporter.report_at("terminal_delivery", &caught);
            }
        }));
    }

    /// `sendFailedPrChecks(context, taskId, projectId)`: asks the task's agent to fix what failed. The message
    /// waits when no agent can take it.
    ///
    /// # Errors
    /// When nothing needs fixing, the platform cannot be asked, or the message cannot be sent or held.
    pub async fn send_failed_pr_checks(
        &self,
        links: &PrLinks,
        task_id: &str,
        project_id: Option<&str>,
        longest_message: usize,
    ) -> Result<PrChecksSendResult, GitActionError> {
        let asking = links.failed_checks_message(task_id, project_id, longest_message);
        let checks = asking.await?;
        let count = checks.count;
        let session_id = match task_send_target(&*self.sessions, task_id) {
            TaskSendTarget::Paste { session_id } => session_id,
            TaskSendTarget::Hold {
                session_id,
                outcome,
            } => {
                let message = HoldTaskMessage {
                    project_id: checks.project_id,
                    task_id: task_id.to_owned(),
                    message: checks.message,
                    sent_to_session: session_id,
                    ..HoldTaskMessage::default()
                };
                let held = self
                    .held
                    .hold(&message, None)
                    .map_err(GitActionError::of_agents)?;
                if let HoldOutcome::Refused { error } = held {
                    return Err(refused(error));
                }
                let outcome = match outcome {
                    ChangesCommentResultOutcome::Sent => PrChecksSendResultOutcome::Sent,
                    ChangesCommentResultOutcome::Held => PrChecksSendResultOutcome::Held,
                };
                return Ok(PrChecksSendResult { outcome, count });
            }
        };
        let options = PasteOptions {
            source: "pr-checks".to_owned(),
            bracketed: true,
            verifier: self.verifier_of(&session_id),
            ..PasteOptions::default()
        };
        let pasting = self.terminal.submit(&session_id, &checks.message, options);
        pasting.await.map_err(|error| {
            let told = self.paste_errors.sender_message(&*error);
            told.map_or_else(|| GitActionError::of_agents(error), refused)
        })?;
        Ok(PrChecksSendResult {
            outcome: PrChecksSendResultOutcome::Sent,
            count,
        })
    }
}

/// Whether a paste ended before the agent saw anything of it.
fn never_arrived(report: &InjectionReport) -> bool {
    report.outcome != InjectionOutcome::Confirmed && !report.may_have_reached_agent
}

#[cfg(test)]
mod tests {
    use crate::test_support::board::replay_board;

    #[tokio::test]
    async fn sends_the_failed_checks_to_the_agent() {
        replay_board("send-failed-checks").await;
    }
}
