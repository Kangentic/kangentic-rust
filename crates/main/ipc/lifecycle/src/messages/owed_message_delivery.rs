//! `owed-message-delivery.ts`: the messages of a column for an agent that waits for its slot. They are kept with
//! its session, and sent one after the other once it starts.

use std::fmt;
use std::rc::Rc;

use kangentic_automations::app::{InjectionOutcome, InjectionReport as SentReport};
use kangentic_automations::turn_end::turn_app::AgentMessage;
use kangentic_automations::turn_end::{AgentMessages, BackgroundPaste, PasteSource};
use kangentic_automations::{SentMessageRuns, WithRuns};
use kangentic_db_repositories::{OwedMessage, RepositoryError, SessionRepository};
use kangentic_pty_lifecycle::terminal_submit::{
    CommandVerifier, InjectionCommand, InjectionVerifyMode,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{SessionRecordStatus, SessionStatus};
use kangentic_transition_engine::messages::owed_messages::owed_messages_of;
use kangentic_transition_engine::messages::terminal_submit_scheduler::{
    InjectionReport, ReportOutcome, ScheduleKeystrokesOptions, TerminalSubmitScheduler,
};

use crate::app::{Failure, Sessions};
use crate::messages::auto_command_outcome::{AutoCommandOutcomes, MessagedTask};
use crate::projects::project_repos::ProjectRepos;

/// Hears what became of a message. What it fails with is only logged.
pub type OnMessageOutcome = Rc<dyn Fn(InjectionReport) -> Result<(), Failure>>;

/// `deliverAgentMessageInBackground`
pub trait BackgroundMessages {
    fn send(&self, message: AgentMessage, on_outcome: OnMessageOutcome);
}

/// `scheduleKeystrokes`
pub trait KeystrokeScheduler {
    fn schedule(
        &self,
        task_id: &str,
        session_id: &str,
        command: InjectionCommand,
        options: ScheduleKeystrokesOptions,
    );
}

impl KeystrokeScheduler for TerminalSubmitScheduler {
    fn schedule(
        &self,
        task_id: &str,
        session_id: &str,
        command: InjectionCommand,
        options: ScheduleKeystrokesOptions,
    ) {
        self.schedule_keystrokes(task_id, session_id, &[command], options);
    }
}

/// `deliverAgentMessageInBackground` with everything its report says. The one of `kangentic-automations` leaves out
/// what a card shows: the command, the draft that was lost and the restart.
#[derive(Clone)]
pub struct MessagesInBackground {
    pub scheduler: Rc<dyn KeystrokeScheduler>,
    pub messages: Rc<AgentMessages>,
}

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
        unconfirmed_commands: if was_pasted {
            Vec::new()
        } else {
            commands.clone()
        },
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

impl BackgroundMessages for MessagesInBackground {
    fn send(&self, message: AgentMessage, on_outcome: OnMessageOutcome) {
        let AgentMessage {
            task_id,
            session_id,
            message: text,
            mode,
            verifier,
            freshly_spawned,
        } = message;
        if self.messages.should_paste(&text) {
            let into_running_turn =
                self.messages
                    .pastes_mid_turn(&session_id, mode, freshly_spawned);
            let (task, pasted) = (task_id.clone(), text.clone());
            self.messages.paste_in_background(BackgroundPaste {
                task_id,
                session_id,
                message: text,
                on_outcome: Box::new(move |sent| {
                    if let Err(error) = on_outcome(report_of_paste(&task, &pasted, sent)) {
                        let task = js::first_units(&task, 8);
                        tracing::error!(
                            "[agent-message] Outcome handler threw for task {task}: {error}"
                        );
                    }
                }),
                accept_held: false,
                into_running_turn,
                source: PasteSource::Automation,
                on_entered: None,
            });
            return;
        }
        let command = InjectionCommand {
            text,
            verify: InjectionVerifyMode::Submitted,
            escalatable: None,
        };
        let options = ScheduleKeystrokesOptions {
            freshly_spawned,
            verifier,
            mode: Some(mode),
            on_outcome: Some(Rc::new(move |report| {
                if let Err(error) = on_outcome(report) {
                    tracing::error!("[TerminalSubmitScheduler] onOutcome handler threw: {error}");
                }
            })),
            ..ScheduleKeystrokesOptions::default()
        };
        self.scheduler
            .schedule(&task_id, &session_id, command, options);
    }
}

impl fmt::Debug for MessagesInBackground {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MessagesInBackground")
            .finish_non_exhaustive()
    }
}

/// `isStillOwed`: the message did not go out, and its session was paused with it, so the next agent gets it.
/// `swimlane_id` is the task's column, and `None` when the task is gone.
///
/// # Errors
/// When the sessions cannot be read.
pub fn is_still_owed(
    sessions: &SessionRepository<'_>,
    report: &InjectionReport,
    swimlane_id: Option<&str>,
) -> Result<bool, RepositoryError> {
    let Some(swimlane_id) = swimlane_id.filter(|_| !report.text_reached_agent) else {
        return Ok(false);
    };
    let record = sessions.find_by_any_id(&report.session_id)?;
    Ok(record.is_some_and(|record| {
        record.status == SessionRecordStatus::Suspended
            && !owed_messages_of(record.owed_messages.as_deref(), swimlane_id).is_empty()
    }))
}

/// The messages owed to one session that starts.
#[derive(Clone)]
pub struct OwedDelivery {
    pub project_id: String,
    pub task_id: String,
    pub session_id: String,
    pub messages: Vec<OwedMessage>,
    pub verifier: Option<CommandVerifier>,
}

impl fmt::Debug for OwedDelivery {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OwedDelivery")
            .field("task_id", &self.task_id)
            .field("session_id", &self.session_id)
            .field("messages", &self.messages)
            .finish_non_exhaustive()
    }
}

#[derive(Clone)]
pub struct OwedMessages {
    pub repos: ProjectRepos,
    pub sessions: Rc<dyn Sessions>,
    pub outcomes: AutoCommandOutcomes,
    pub sent_runs: Rc<SentMessageRuns>,
    pub messages: Rc<dyn BackgroundMessages>,
}

/// A delivery under way.
struct Sending {
    parts: OwedMessages,
    delivery: OwedDelivery,
    task_title: String,
}

impl OwedMessages {
    /// `oweMessagesWhileQueued`: keeps the messages with a session that waits. `false` when there is nothing to
    /// keep, or the session does not wait.
    ///
    /// # Errors
    /// When the sessions cannot be read or written.
    pub fn owe_while_queued(
        &self,
        project_id: &str,
        session_id: &str,
        swimlane_id: &str,
        messages: &[OwedMessage],
    ) -> Result<bool, Failure> {
        let status = || self.sessions.get(session_id).map(|session| session.status);
        if messages.is_empty() || status() != Some(SessionStatus::Queued) {
            return Ok(false);
        }
        let repos = self.repos.of(Some(project_id))?;
        let sessions = repos.sessions();
        let record = sessions.find_by_any_id(session_id)?;
        let stored = record
            .as_ref()
            .and_then(|record| record.owed_messages.as_deref());
        let mut owed = owed_messages_of(stored, swimlane_id);
        owed.extend_from_slice(messages);
        Ok(sessions.mark_messages_owed(session_id, swimlane_id, &owed)?)
    }

    /// `unlessStillOwed`: `on_outcome` hears nothing while the next agent will get the message.
    #[must_use]
    pub fn unless_still_owed(
        &self,
        project_id: &str,
        task_id: &str,
        on_outcome: OnMessageOutcome,
    ) -> OnMessageOutcome {
        let (repos, project_id, task_id) = (
            self.repos.clone(),
            project_id.to_owned(),
            task_id.to_owned(),
        );
        Rc::new(move |report| {
            let is_owed = {
                let repos = repos.kept(&project_id)?;
                let task = repos.tasks().get_by_id(&task_id)?;
                let swimlane_id = task.as_ref().map(|task| task.swimlane_id.as_str());
                is_still_owed(&repos.sessions(), &report, swimlane_id)?
            };
            if is_owed { Ok(()) } else { on_outcome(report) }
        })
    }

    /// `revisingSentRun`: the run that says "Sent" is put right first.
    #[must_use]
    pub fn revising_sent_run(
        &self,
        project_id: &str,
        run_id: Option<String>,
        on_outcome: OnMessageOutcome,
    ) -> OnMessageOutcome {
        let (repos, project_id) = (self.repos.clone(), project_id.to_owned());
        let with_runs: WithRuns = Box::new(move |work| {
            work(&repos.of(Some(&project_id))?.automation_runs());
            Ok(())
        });
        let revise = self.sent_runs.revising(with_runs, run_id, Box::new(|_| {}));
        Rc::new(move |report| {
            revise(&sent_report(&report));
            on_outcome(report)
        })
    }

    /// `deliverOwedMessages`: each message goes out once the one before it did. Those after one that never
    /// reached the agent are reported as it was.
    ///
    /// # Errors
    /// When the project cannot be read.
    pub fn deliver(&self, delivery: OwedDelivery) -> Result<(), Failure> {
        if delivery.messages.is_empty() {
            return Ok(());
        }
        let task = {
            let repos = self.repos.of(Some(&delivery.project_id))?;
            repos.tasks().get_by_id(&delivery.task_id)?
        };
        if let Some(task) = task {
            let sending = Sending {
                parts: self.clone(),
                delivery,
                task_title: task.title,
            };
            Rc::new(sending).send_from(0);
        }
        Ok(())
    }
}

impl Sending {
    fn report(self: &Rc<Self>, owed: &OwedMessage, report: InjectionReport) -> Result<(), Failure> {
        let OwedDelivery {
            project_id,
            task_id,
            ..
        } = &self.delivery;
        let this = self.clone();
        let to_card: OnMessageOutcome = Rc::new(move |report| {
            let task = MessagedTask {
                project_id: Some(&this.delivery.project_id),
                id: &this.delivery.task_id,
                title: &this.task_title,
            };
            this.parts.outcomes.report(task, &report)
        });
        let to_row = self
            .parts
            .revising_sent_run(project_id, owed.run_id.clone(), to_card);
        self.parts.unless_still_owed(project_id, task_id, to_row)(report)
    }

    fn send_from(self: &Rc<Self>, index: usize) {
        let Some(owed) = self.delivery.messages.get(index) else {
            return;
        };
        let message = AgentMessage {
            task_id: self.delivery.task_id.clone(),
            session_id: self.delivery.session_id.clone(),
            message: owed.message.clone(),
            mode: owed.mode,
            verifier: self.delivery.verifier.clone(),
            freshly_spawned: index == 0,
        };
        let this = self.clone();
        self.parts
            .messages
            .send(message, Rc::new(move |report| this.after(index, report)));
    }

    /// What became of a message decides about those after it.
    fn after(self: &Rc<Self>, index: usize, report: InjectionReport) -> Result<(), Failure> {
        let Some([owed, unsent @ ..]) = self.delivery.messages.get(index..) else {
            return Ok(());
        };
        self.report(owed, report.clone())?;
        if report.outcome != ReportOutcome::Cancelled && report.text_reached_agent {
            self.send_from(index + 1);
            return Ok(());
        }
        for owed in unsent {
            let as_unsent = InjectionReport {
                commands: vec![owed.message.clone()],
                unconfirmed_commands: vec![owed.message.clone()],
                discarded_draft: None,
                interrupted_turn: false,
                text_reached_agent: false,
                ..report.clone()
            };
            self.report(owed, as_unsent)?;
        }
        Ok(())
    }
}

impl fmt::Debug for OwedMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OwedMessages")
            .finish_non_exhaustive()
    }
}
