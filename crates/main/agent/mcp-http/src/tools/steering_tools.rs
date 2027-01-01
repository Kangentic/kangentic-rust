//! `steering-tools.ts`: an agent sends another agent a message, resumes a paused one, and reads what was sent.

use std::sync::Arc;

use futures_util::future::{BoxFuture, FutureExt};

use kangentic_artifacts::artifacts::design_agent::send::{
    DesignAgentDelivery, DesignAgentGateway, DesignSend,
};
use kangentic_artifacts::artifacts::design_roles::{
    DesignRole, DesignSendArrival, DesignSendRefusal, SEND_FOR_EVALUATION_PARAMETER,
    design_send_reply, send_agent_parameter, send_description_lead, send_task_id_parameter,
};
use kangentic_automations::held_messages::{HoldOutcome, HoldTaskMessage};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{
    HeldMessageCaller, SentSessionMessageRepository, SessionRepository, TaskRepository,
};
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_mcp_server::schema::{SchemaExt, boolean, number, object, one_of, string};
use kangentic_mcp_server::{Access, Definition, ToolCall, ToolResult};
use kangentic_shared_domain::js::{stringify_pretty, trim};
use kangentic_shared_domain::sessions::ResumeBlockReason;
use kangentic_shared_types::{Number, OrUnknown, SentSessionMessageStatus, Task};
use serde::Deserialize;
use serde_json::json;

use crate::blocking::steps_may_block;
use crate::error::ToolError;
use crate::js::{Arguments, cut, filled};
use crate::request::caller_task::resolve_caller_task_id;
use crate::request::context::{CommandContext, in_database};
use crate::request::forward::project_selector;
use crate::request::handler_helpers::with_project;
use crate::request::project_resolver::{RequestResolver, ResolvedProject};
use crate::request::toolbox::{Answer, Toolbox};
use crate::tools::agent_sessions::AgentSessions;
use crate::tools::session_send::{
    DeliverWhen, Recorder, SendOutcome, SendRequest, Sent, SessionSends,
};

const SEND_TOOL: &str = "kangentic_send_session_message";

/// `holdTaskMessage`
pub trait HeldMessages: Send + Sync {
    /// Holds a message for the task's next agent. `admit` says why it may not after all, and is asked last,
    /// because it counts the message.
    ///
    /// # Errors
    /// When the board cannot be read or written.
    fn hold(
        &self,
        message: HoldTaskMessage,
        admit: &dyn Fn() -> Option<String>,
    ) -> Result<HoldOutcome, ToolError>;
}

/// Holds the message of a call that resumes a task.
pub type HoldNow = Box<dyn FnOnce() -> Result<HoldOutcome, ToolError> + Send>;

pub struct ResumeRequest {
    pub project_id: String,
    pub task_id: String,
    pub caller_session_id: Option<String>,
    /// Runs once nothing speaks against the resume, and before it starts.
    pub hold_message: Option<HoldNow>,
}

/// Why a paused agent is not resumed for the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResumeRefusal {
    NotOwner,
    Column(ResumeBlockReason),
    NotPaused,
    WorkflowPaused,
    WorkflowRecovery,
    /// The message could not be held, and why.
    Hold(String),
}

/// How a resume ended. `held` is whether the call's message is held for the task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResumeEnd {
    Refused(ResumeRefusal),
    Resumed { held: bool },
    Queued { held: bool },
    InFlight { held: bool },
    Superseded { held: bool },
    Failed { held: bool, error: String },
}

#[derive(Debug, Clone, PartialEq)]
pub enum ResumeOutcome {
    /// The agent runs already and takes input. Nothing was held.
    Live {
        session_id: String,
    },
    Ended {
        display_id: Number,
        end: ResumeEnd,
    },
}

/// `resumeTaskForAgent`
pub trait TaskResumes: Send + Sync {
    fn resume(
        &self,
        request: ResumeRequest,
    ) -> BoxFuture<'static, Result<ResumeOutcome, ToolError>>;
}

/// A message as it is pasted into the session of a Design agent.
pub struct DesignPaste {
    pub session_id: String,
    pub text: String,
    /// To be called when the message went in.
    pub landed: Arc<dyn Fn() + Send + Sync>,
}

/// Pastes a message once the Design agent is there.
pub type PasteDesign = Box<dyn FnOnce(DesignPaste) -> BoxFuture<'static, SendOutcome> + Send>;

/// The Design agents of the tasks.
pub trait DesignAgent: Send + Sync {
    /// # Errors
    /// When the project cannot be read.
    fn is_set(&self, project_id: &str) -> Result<bool, ToolError>;

    /// Why nothing can be sent to the task's Design agent now.
    ///
    /// # Errors
    /// When the project or the task cannot be read.
    fn refusal(&self, project_id: &str, task_id: &str) -> Result<Option<String>, ToolError>;

    fn is_up(&self, task_id: &str) -> bool;

    fn live_session(&self, task_id: &str) -> Option<String>;

    /// The agent starts, or a message is on its way to it.
    fn arriving(&self, project_id: &str, task_id: &str) -> bool;

    /// Starts the agent when none runs, and has `paste` paste the message. Its place among the messages to
    /// the task is taken at the call.
    fn deliver(
        &self,
        send: DesignSend,
        paste: PasteDesign,
    ) -> BoxFuture<'static, Result<SendOutcome, ToolError>>;
}

impl DesignAgent for DesignAgentGateway {
    fn is_set(&self, project_id: &str) -> Result<bool, ToolError> {
        Ok(Self::is_set(self, project_id)?)
    }

    fn refusal(&self, project_id: &str, task_id: &str) -> Result<Option<String>, ToolError> {
        let refusal = Self::refusal(self, project_id, task_id)?;
        Ok(refusal.map(|refusal| refusal.to_string()))
    }

    fn is_up(&self, task_id: &str) -> bool {
        Self::is_up(self, task_id)
    }

    fn live_session(&self, task_id: &str) -> Option<String> {
        Self::live_session(self, task_id)
    }

    fn arriving(&self, project_id: &str, task_id: &str) -> bool {
        Self::arriving(self, project_id, task_id)
    }

    fn deliver(
        &self,
        send: DesignSend,
        paste: PasteDesign,
    ) -> BoxFuture<'static, Result<SendOutcome, ToolError>> {
        let paste = |delivery: DesignAgentDelivery| {
            let (session_id, text) = (delivery.session_id.clone(), delivery.text.clone());
            let pasting = paste(DesignPaste {
                session_id,
                text,
                landed: Arc::new(move || delivery.landed()),
            });
            async move { Ok(pasting.await) }
        };
        Self::deliver(self, send, paste).boxed()
    }
}

/// What the steering tools of one caller work with.
#[derive(Clone)]
pub struct SteeringTools {
    pub sends: Arc<SessionSends>,
    pub sessions: Arc<dyn AgentSessions>,
    pub held: Arc<dyn HeldMessages>,
    /// `None` while the app starts.
    pub resumes: Option<Arc<dyn TaskResumes>>,
    pub design_agent: Option<Arc<dyn DesignAgent>>,
    /// What the caller has to do with designs, for the texts of the send tool.
    pub design_role: DesignRole,
    pub caller_session_id: Option<String>,
}

/// Which of a task's agents a call is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AgentOfTask {
    Task,
    Design,
}

/// The answer when a call names a task nobody knows.
pub(crate) fn no_such_task(reference: &str) -> ToolResult {
    ToolResult::error(format!(
        "No task found for \"{reference}\". Use kangentic_list_tasks or kangentic_find_task to get a valid task ID."
    ))
}

#[must_use]
pub fn held_message_reply(display_id: Number) -> String {
    format!(
        "Held for task #{display_id}: no agent is running on it. It goes out when an agent starts or resumes there, and is cleared if the task moves to Done, To Do or Backlog, or is archived or deleted. Opening the task resumes a paused agent without sending it. If the owner wants it delivered now, call kangentic_resume_task for task #{display_id}: it resumes the paused agent with this message in its opening message."
    )
}

/// What a call that resumes a task answers. `Refused` and `Failed` are errors.
#[must_use]
pub fn resume_task_reply(display_id: Number, end: &ResumeEnd) -> String {
    let task = format!("task #{display_id}");
    let with_message = |text: String, held: bool, place: &str| {
        if held {
            format!("{text} Your message {place}.")
        } else {
            text
        }
    };
    match end {
        ResumeEnd::Refused(refusal) => resume_refusal_reply(display_id, refusal),
        ResumeEnd::Resumed { held } => {
            let messages = if *held {
                "Your message, and any other held for the task, is in its opening message."
            } else {
                "Any message held for the task is in its opening message."
            };
            format!(
                "Resumed {task}'s agent. {messages} kangentic_get_session_messages_sent shows each one as delivered_from_hold once it lands."
            )
        }
        ResumeEnd::Queued { held } => with_message(
            format!(
                "The column of {task} is at its agent limit, so its agent's start is queued and runs when a slot frees."
            ),
            *held,
            "is held and goes in that start's opening message",
        ),
        ResumeEnd::InFlight { held } => with_message(
            format!("Task #{display_id}'s agent is already starting or resuming."),
            *held,
            "is held and goes in its opening message, or to the agent once it is up and idle if that opening was already sent",
        ),
        ResumeEnd::Superseded { held } => with_message(
            format!(
                "The resume of {task} was cancelled: a Pause, a move or another resume took over."
            ),
            *held,
            "is still held for its next agent",
        ),
        ResumeEnd::Failed { held, error } => with_message(
            format!("The agent of {task} did not resume: {error}"),
            *held,
            "is still held for its next agent",
        ),
    }
}

fn resume_refusal_reply(display_id: Number, refusal: &ResumeRefusal) -> String {
    match refusal {
        ResumeRefusal::NotOwner => format!(
            "Refused: only the owner resumes a paused task. Make this call from a Command Terminal, or in a turn the owner started by asking for it. Nothing was held. To leave a message for task #{display_id}'s next agent, use kangentic_send_session_message."
        ),
        ResumeRefusal::Column(ResumeBlockReason::Todo) => format!(
            "Refused: task #{display_id} is in To Do, where no agent runs. Move it to a column that starts an agent with kangentic_move_task. Nothing was held."
        ),
        ResumeRefusal::Column(ResumeBlockReason::Done) => format!(
            "Refused: task #{display_id} is in Done. Move it out of Done with kangentic_move_task to work on it again. Nothing was held."
        ),
        ResumeRefusal::Column(ResumeBlockReason::Archived) => format!(
            "Refused: task #{display_id} is archived. Restore it to the board to work on it again. Nothing was held."
        ),
        ResumeRefusal::NotPaused => format!(
            "Refused: task #{display_id} has no paused agent to resume. Its agent never started, or it ended. Starting one is a move: kangentic_move_task into a column that starts an agent. Nothing was held; kangentic_send_session_message holds a message for that agent."
        ),
        ResumeRefusal::WorkflowPaused => format!(
            "Refused: task #{display_id} is in a paused workflow, which holds its agent. Resume the workflow with kangentic_resume_workflow first. Nothing was held."
        ),
        ResumeRefusal::WorkflowRecovery => format!(
            "Refused: a workflow recovery is about to start task #{display_id}'s agent, and it owns that start. Nothing was held; kangentic_send_session_message holds a message that rides it."
        ),
        ResumeRefusal::Hold(error) => error.clone(),
    }
}

/// A `taskId` that means the caller's own task. Agents also write "null" for that.
fn names_no_task(task_id: Option<&str>) -> bool {
    task_id.is_none_or(|task_id| {
        let name = trim(task_id).to_lowercase();
        ["", "null", "undefined", "none"].contains(&name.as_str())
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SendInput {
    task_id: Option<String>,
    agent: Option<AgentOfTask>,
    session_id: Option<String>,
    message: String,
    deliver_when: Option<String>,
    #[serde(default)]
    for_evaluation: bool,
}

/// Writes down what became of a message to a Design agent. One that fails is reported, and the send goes on.
struct DesignRecord {
    project: ResolvedProject,
    task_id: String,
    message: String,
    caller: HeldMessageCaller,
}

impl DesignRecord {
    fn write(&self, status: SentSessionMessageStatus, error: Option<&str>) {
        let written = in_database(&*self.project.context, |connection| {
            SentSessionMessageRepository::new(connection, &SystemStamps).insert_for_design_agent(
                &self.task_id,
                &self.caller,
                &self.message,
                status,
                error,
            )
        });
        if let Err(caught) = written {
            let reports = &self.project.reports;
            reports.tool_stage_failed(SEND_TOOL, "design_record", caught.caught());
        }
    }
}

fn is_refusal(error: &ToolError) -> bool {
    error.caught().error().name.as_deref() == Some(RefusalError::NAME)
}

impl SteeringTools {
    pub(crate) fn caller_task_id(&self) -> Option<String> {
        resolve_caller_task_id(self.caller_session_id.as_deref(), Some(&*self.sessions))
    }

    fn is_design_agent(&self) -> bool {
        let caller = self.caller_session_id.as_deref();
        let designs_for = caller.and_then(|caller| self.sessions.design_agent_for(caller));
        designs_for.is_some_and(|task_id| !task_id.is_empty())
    }

    /// Who calls, for the log of sent messages.
    fn caller(&self) -> HeldMessageCaller {
        let session_id = self.caller_session_id.as_deref();
        HeldMessageCaller {
            caller_session_id: self.caller_session_id.clone(),
            caller_task_id: self.caller_task_id(),
            caller_project_id: session_id
                .and_then(|session_id| self.sessions.project_of(session_id)),
        }
    }

    /// Writes down what became of a message to a task's own agent.
    fn recorder(&self, context: &Arc<dyn CommandContext>) -> Recorder {
        let (tools, context) = (self.clone(), Arc::clone(context));
        Arc::new(move |sent| {
            // Before the database: who calls is asked of the core's thread, and that one may wait for the database.
            let caller = tools.caller();
            in_database(&*context, |connection| {
                SentSessionMessageRepository::new(connection, &SystemStamps).insert(
                    sent.target_session_id,
                    &caller,
                    sent.message,
                    sent.status,
                    sent.error,
                )
            })?;
            Ok(())
        })
    }

    async fn send_to_design_agent(self, project: ResolvedProject, input: SendInput) -> Answer {
        let refused = |refusal: DesignSendRefusal| Ok(ToolResult::error(refusal.to_string()));
        let caller = self.caller();
        let names_own_task = names_no_task(input.task_id.as_deref());
        let is_elsewhere = caller
            .caller_project_id
            .as_ref()
            .is_some_and(|caller_project| *caller_project != project.project_id);
        if names_own_task && caller.caller_task_id.is_some() && is_elsewhere {
            return refused(DesignSendRefusal::OtherProject);
        }
        let named = input.task_id.filter(|_| !names_own_task);
        let Some(reference) = named.or_else(|| caller.caller_task_id.clone()) else {
            return refused(DesignSendRefusal::NoTask);
        };
        let Some(task) = project.context.task(&reference)? else {
            let own = if caller.caller_task_id.is_some() {
                ", or leave taskId out to mean your own task"
            } else {
                ""
            };
            return Ok(ToolResult::error(format!(
                "No task found for \"{reference}\". Use kangentic_list_tasks or kangentic_find_task to get a valid task ID{own}."
            )));
        };
        let number = task.display_id;
        let Some(design_agent) = &self.design_agent else {
            return refused(DesignSendRefusal::NoneSet);
        };
        if !design_agent.is_set(&project.project_id)? {
            return refused(DesignSendRefusal::NoneSet);
        }
        let is_outside = caller.caller_task_id.as_ref() != Some(&task.id);
        if is_outside && !input.for_evaluation {
            return refused(DesignSendRefusal::NotYourTask(number.to_string()));
        }
        if let Some(refusal) = design_agent.refusal(&project.project_id, &task.id)? {
            return Ok(ToolResult::error(refusal));
        }
        if is_outside {
            let session = cut(self.caller_session_id.as_deref().unwrap_or("none"), 8);
            tracing::info!(
                "[DESIGN-AGENT] outside send for evaluation (task #{number}, session {session})"
            );
        }
        let send = DesignSend {
            project_id: project.project_id.clone(),
            task_id: task.id.clone(),
            message: input.message.clone(),
        };
        let deliver_when = deliver_when(input.deliver_when.as_deref());
        let record = Arc::new(DesignRecord {
            project,
            task_id: task.id.clone(),
            message: input.message,
            caller,
        });
        let paste = self.paste_design(deliver_when, Arc::clone(&record));
        if design_agent.is_up(&task.id) {
            return match design_agent.deliver(send, paste).await {
                Ok(Ok(sent)) => {
                    let arrival = if sent.status == SentSessionMessageStatus::Queued {
                        DesignSendArrival::AfterTurn
                    } else {
                        DesignSendArrival::Delivered
                    };
                    Ok(ToolResult::text(design_send_reply(number, arrival)))
                }
                Ok(Err(error)) => Ok(ToolResult::error(error)),
                Err(error) if is_refusal(&error) => Ok(ToolResult::error(format!(
                    "Task #{number}'s Design agent did not take the message. {error}"
                ))),
                Err(error) => Err(error),
            };
        }
        if !self.sends.reserve_hold_slot(&format!("design:{}", task.id)) {
            return Ok(ToolResult::error(format!(
                "Rate limit: task #{number}'s Design agent has already been sent a burst of messages in the last few minutes. This ceiling exists to stop runaway send loops; wait for the window to roll off before sending again."
            )));
        }
        let delivery = design_agent.deliver(send, paste);
        // The start takes longer than an agent should wait, so the answer goes out before it.
        tokio::spawn(steps_may_block(move || async move {
            let error = match delivery.await {
                Ok(Ok(_)) => return,
                Ok(Err(error)) => {
                    tracing::warn!(
                        "[DESIGN-AGENT] a message for task #{number} did not go in: {error}"
                    );
                    return;
                }
                Err(error) => error,
            };
            tracing::warn!("[DESIGN-AGENT] a message for task #{number} did not go in: {error}");
            record.write(SentSessionMessageStatus::Failed, Some(&error.to_string()));
            if !is_refusal(&error) {
                let reports = &record.project.reports;
                reports.tool_stage_failed(SEND_TOOL, "design_start", error.caught());
            }
        }));
        Ok(ToolResult::text(design_send_reply(
            number,
            DesignSendArrival::Starting,
        )))
    }

    /// Pastes a message into the Design agent's session, and writes down what became of the sender's words.
    fn paste_design(&self, deliver_when: DeliverWhen, record: Arc<DesignRecord>) -> PasteDesign {
        let (sends, caller_session_id) = (Arc::clone(&self.sends), self.caller_session_id.clone());
        Box::new(move |paste| {
            let landed = paste.landed;
            let request = SendRequest {
                target_session_id: paste.session_id,
                message: paste.text,
                caller_session_id,
                deliver_when,
                record: Arc::new(move |sent| {
                    if matches!(
                        sent.status,
                        SentSessionMessageStatus::Delivered | SentSessionMessageStatus::Queued
                    ) {
                        landed();
                    }
                    record.write(sent.status, sent.error);
                    Ok(())
                }),
            };
            async move { sends.send(request).await }.boxed()
        })
    }

    fn hold(
        &self,
        project_id: &str,
        task: &Task,
        message: String,
        caller: HeldMessageCaller,
    ) -> Result<HoldOutcome, ToolError> {
        let admit = || {
            (!self.sends.reserve_hold_slot(&task.id)).then(|| {
                format!(
                    "Rate limit: task #{} has already had a burst of messages held for it in the last few minutes. This ceiling exists to stop runaway send loops; wait for the window to roll off before sending again.",
                    task.display_id
                )
            })
        };
        let message = HoldTaskMessage {
            project_id: project_id.to_owned(),
            task_id: task.id.clone(),
            message,
            caller,
            ..HoldTaskMessage::default()
        };
        self.held.hold(message, &admit)
    }

    async fn deliver_to_live_session(
        &self,
        project: &ResolvedProject,
        session_id: String,
        message: String,
        deliver_when: DeliverWhen,
    ) -> ToolResult {
        let owner = self.sessions.project_of(&session_id);
        if owner.is_some_and(|owner| !owner.is_empty() && owner != project.project_id) {
            return ToolResult::error(format!(
                "Session {session_id} belongs to a different project than \"{}\". Pass `project` naming the session's own project so the send is recorded against it.",
                project.project_name
            ));
        }
        let outcome = self.sends.send(SendRequest {
            target_session_id: session_id,
            message,
            caller_session_id: self.caller_session_id.clone(),
            deliver_when,
            record: self.recorder(&project.context),
        });
        match outcome.await {
            Ok(sent) => ToolResult::text(sent_reply(&sent)),
            Err(error) => ToolResult::error(error),
        }
    }

    /// The task a session belongs to, whether it runs or not.
    fn task_of_session(
        &self,
        project: &ResolvedProject,
        session_id: &str,
    ) -> Result<Option<String>, ToolError> {
        if let Some(task_id) = self.sessions.task_of(session_id) {
            return Ok(Some(task_id));
        }
        let record = in_database(&*project.context, |connection| {
            SessionRepository::new(connection, &SystemStamps).find_by_any_id(session_id)
        })?;
        Ok(record.map(|record| record.task_id))
    }

    /// The running session of a task that takes input.
    fn writable_session_of(&self, task: &Task) -> Option<String> {
        let live = self.sessions.live_session_of_task(&task.id);
        if let Some(live) = live.filter(|live| self.sessions.is_writable(live)) {
            return Some(live);
        }
        // The board's own note of the session can be behind, and name one that is another task's by now.
        let noted = task.session_id.clone().filter(|noted| !noted.is_empty())?;
        let is_its_own = |noted: &String| {
            self.sessions.is_writable(noted)
                && self
                    .sessions
                    .task_of(noted)
                    .is_none_or(|owner| owner == task.id)
        };
        Some(noted).filter(is_its_own)
    }

    async fn send_to_task_agent(self, project: ResolvedProject, input: SendInput) -> Answer {
        let task_by_id = |task_id: &str| {
            in_database(&*project.context, |connection| {
                TaskRepository::new(connection, &SystemStamps).get_by_id(task_id)
            })
        };
        let mut task = None;
        if let Some(reference) = &input.task_id {
            task = project.context.task(reference)?;
            if task.is_none() {
                return Ok(no_such_task(reference));
            }
        }
        if let Some(session_id) = &input.session_id {
            let owner = self.task_of_session(&project, session_id)?;
            match (&task, owner) {
                (Some(task), Some(owner)) if owner != task.id => {
                    let owner = match task_by_id(&owner)? {
                        Some(owner) => format!("task #{}", owner.display_id),
                        None => "a different task".to_owned(),
                    };
                    return Ok(ToolResult::error(format!(
                        "Session {session_id} belongs to {owner}, not task #{}. Pass that task's own session, or taskId alone.",
                        task.display_id
                    )));
                }
                (Some(task), None) if !self.sessions.is_writable(session_id) => {
                    return Ok(ToolResult::error(format!(
                        "Session {session_id} is not a session of task #{} in \"{}\". Pass taskId alone, or a session id from kangentic_list_sessions.",
                        task.display_id, project.project_name
                    )));
                }
                (None, Some(owner)) => task = task_by_id(&owner)?,
                _ => {}
            }
        }
        let named = input
            .session_id
            .clone()
            .filter(|session_id| self.sessions.is_writable(session_id));
        let target = named.or_else(|| self.writable_session_of(task.as_ref()?));
        if let Some(target) = target {
            let deliver_when = deliver_when(input.deliver_when.as_deref());
            let sending =
                self.deliver_to_live_session(&project, target, input.message, deliver_when);
            return Ok(sending.await);
        }
        let Some(task) = task else {
            return Ok(ToolResult::error(format!(
                "Session {} is not running and no task in \"{}\" owns it, so there is nothing to hold the message for. Pass taskId, or use kangentic_list_sessions.",
                input.session_id.unwrap_or_default(),
                project.project_name
            )));
        };
        if self.caller_task_id().as_ref() == Some(&task.id) {
            return Ok(ToolResult::error(
                "Refused: a session cannot send a message to its own task. To continue your own work, just keep going - this tool is for steering a DIFFERENT task.",
            ));
        }
        let held = self.hold(&project.project_id, &task, input.message, self.caller());
        Ok(match held? {
            HoldOutcome::Held { display_id, .. } => {
                ToolResult::text(held_message_reply(display_id))
            }
            HoldOutcome::Refused { error } => ToolResult::error(error),
        })
    }

    async fn send(self, resolver: Arc<RequestResolver>, call: ToolCall) -> Answer {
        let selector = call.arguments.text("project").map(str::to_owned);
        let mut input: SendInput = call.parse()?;
        if self.is_design_agent() {
            return Ok(ToolResult::error(
                DesignSendRefusal::FromDesignAgent.to_string(),
            ));
        }
        input.session_id = input.session_id.filter(|session_id| !session_id.is_empty());
        if input.agent == Some(AgentOfTask::Design) {
            if input.session_id.is_some() {
                return Ok(ToolResult::error(
                    DesignSendRefusal::TakesNoSession.to_string(),
                ));
            }
            return with_project(&resolver, selector.as_deref(), |project| {
                self.send_to_design_agent(project, input)
            })
            .await;
        }
        input.task_id = input.task_id.filter(|task_id| !task_id.is_empty());
        if input.task_id.is_none() && input.session_id.is_none() {
            return Ok(ToolResult::error(
                "Provide taskId to identify the task to send to (sessionId is optional).",
            ));
        }
        with_project(&resolver, selector.as_deref(), |project| {
            self.send_to_task_agent(project, input)
        })
        .await
    }

    async fn resume(self, resolver: Arc<RequestResolver>, call: ToolCall) -> Answer {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Input {
            task_id: String,
            message: Option<String>,
            project: Option<String>,
        }
        let input: Input = call.parse()?;
        if self.is_design_agent() {
            return Ok(ToolResult::error(
                "Refused: a Design agent only draws. It resumes no task.",
            ));
        }
        let Some(resumes) = self.resumes.clone() else {
            return Ok(ToolResult::error(
                "Resuming a task is not available yet: Kangentic is still starting. Try again in a moment.",
            ));
        };
        with_project(&resolver, input.project.as_deref(), |project| async move {
            let Some(task) = project.context.task(&input.task_id)? else {
                return Ok(no_such_task(&input.task_id));
            };
            let caller = self.caller();
            if caller.caller_task_id.as_ref() == Some(&task.id) {
                return Ok(ToolResult::error(
                    "Refused: a session cannot resume its own task. Your agent is the one running there; just keep going.",
                ));
            }
            let display_id = task.display_id;
            let request = ResumeRequest {
                project_id: project.project_id.clone(),
                task_id: task.id.clone(),
                caller_session_id: self.caller_session_id.clone(),
                hold_message: input.message.clone().map(|message| -> HoldNow {
                    let (tools, project_id) = (self.clone(), project.project_id.clone());
                    Box::new(move || tools.hold(&project_id, &task, message, caller))
                }),
            };
            let (display_id, end) = match (resumes.resume(request).await?, input.message) {
                (ResumeOutcome::Live { .. }, None) => {
                    return Ok(ToolResult::text(format!(
                        "Task #{display_id}'s agent is already running. Nothing to resume."
                    )));
                }
                (ResumeOutcome::Live { session_id }, Some(message)) => {
                    let sending =
                        self.deliver_to_live_session(&project, session_id, message, DeliverWhen::Now);
                    return Ok(sending.await);
                }
                (ResumeOutcome::Ended { display_id, end }, _) => (display_id, end),
            };
            let text = resume_task_reply(display_id, &end);
            Ok(match end {
                ResumeEnd::Refused(_) | ResumeEnd::Failed { .. } => ToolResult::error(text),
                _ => ToolResult::text(text),
            })
        })
        .await
    }
}

fn deliver_when(given: Option<&str>) -> DeliverWhen {
    match given {
        Some("idle") => DeliverWhen::Idle,
        _ => DeliverWhen::Now,
    }
}

fn sent_reply(sent: &Sent) -> String {
    let activity = sent
        .target_activity
        .map_or("unknown", |state| state.as_str());
    stringify_pretty(&json!({
        "status": sent.status,
        "sessionId": sent.session_id,
        "targetActivity": activity,
        "hopDepth": sent.hop_depth,
    }))
}

/// The messages sent to a task or a session, and what became of each.
async fn read_sent_messages(resolver: Arc<RequestResolver>, call: ToolCall) -> Answer {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Input {
        task_id: Option<String>,
        session_id: Option<String>,
        status: Option<SentSessionMessageStatus>,
        project: Option<String>,
    }
    let most = call.arguments.whole("tail").unwrap_or(100);
    let input: Input = call.parse()?;
    let (task_id, session_id) = (filled(input.task_id), filled(input.session_id));
    if task_id.is_some() && session_id.is_some() {
        return Ok(ToolResult::error("Provide taskId or sessionId, not both."));
    }
    if task_id.is_none() && session_id.is_none() {
        return Ok(ToolResult::error(
            "Provide either taskId or sessionId to identify whose messages to read.",
        ));
    }
    with_project(&resolver, input.project.as_deref(), |project| async move {
        let task = match &task_id {
            Some(reference) => match project.context.task(reference)? {
                Some(task) => Some(task),
                None => return Ok(no_such_task(reference)),
            },
            None => None,
        };
        let mut messages = in_database(&*project.context, |connection| {
            let sent = SentSessionMessageRepository::new(connection, &SystemStamps);
            match (&session_id, &task) {
                (Some(session_id), _) => sent.list_for_session(session_id),
                (None, Some(task)) => sent.list_for_task(&task.id),
                (None, None) => Ok(Vec::new()),
            }
        })?;
        if let Some(status) = input.status {
            messages.retain(|sent| sent.status == OrUnknown::Known(status));
        }
        let shown = &messages[messages.len().saturating_sub(most)..];
        Ok(ToolResult::text(stringify_pretty(&json!({
            "total": messages.len(),
            "returned": shown.len(),
            "messages": shown,
        }))))
    })
    .await
}

const SEND_DESCRIPTION: &str = "Send a message to another task's agent, exactly as if it had been typed into that session's input \
    box. This is how one agent steers another: hand off a decision, unblock a stalled agent, answer a \
    question a session is waiting on, or redirect work a newer decision superseded. Pair it with \
    kangentic_get_session_events (watch for `idle` / `idle_hint`) and kangentic_get_transcript to see what \
    the other agent is doing before and after you send. Identify the task with taskId; sessionId is \
    optional. When the task has no running agent (paused, exited, still queued, or never started), the \
    message is HELD for the task instead: it goes out in the opening message of the next agent that starts \
    or resumes there, and is cleared if the task moves to Done, To Do or Backlog, or is archived or \
    deleted. A task in Done holds nothing. Opening a task resumes a paused agent without sending what is \
    held; when the owner wants a message at a paused agent now, kangentic_resume_task resumes it with the \
    message in its opening message. The message is delivered VERBATIM - nothing is prepended, so the \
    receiving agent sees exactly what you wrote and cannot tell it came from another agent. The one \
    change: a held message that rides a resume command line under PowerShell or cmd.exe has each double \
    quote turned into a single quote. Say who you are and why you are writing if that matters; provenance \
    is recorded out-of-band in session_messages_sent, readable via kangentic_get_session_messages_sent. \
    Delivery is not instant: it goes through the same bracketed-paste submit path a human paste uses, and \
    takes longer when nobody has that session's terminal open. Pass `project` to steer a session in a \
    different project.";

/// What the send tool says of itself, which starts with what the caller has to do with designs.
fn send_description(role: DesignRole) -> String {
    match send_description_lead(role) {
        "" => SEND_DESCRIPTION.to_owned(),
        lead => format!("{lead} {SEND_DESCRIPTION}"),
    }
}

pub fn register(toolbox: &mut Toolbox, resolver: &Arc<RequestResolver>, tools: &SteeringTools) {
    let role = tools.design_role;
    let (sender, sending) = (tools.clone(), Arc::clone(resolver));
    toolbox.add(
        Definition::new("kangentic_send_session_message")
            .description(send_description(role))
            .arguments(
                object()
                    .field(
                        "taskId",
                        string().optional().describe(send_task_id_parameter(role)),
                    )
                    .field(
                        "agent",
                        one_of(["task", "design"])
                            .optional()
                            .describe(send_agent_parameter(role)),
                    )
                    .field(
                        "sessionId",
                        string().optional().describe(
                            "Optional Kangentic session UUID (sessions.id) from \
                            kangentic_list_sessions. With taskId it must be that task's session. \
                            Alone, it names the task through its session.",
                        ),
                    )
                    .field(
                        "message",
                        string().min(1).describe(
                            "The message to deliver. Write it as a prompt addressed to the receiving \
                            agent, with enough context to act on alone - it lands in a session that \
                            cannot see your conversation.",
                        ),
                    )
                    .field(
                        "deliverWhen",
                        one_of(["now", "idle"]).optional().describe(
                            "For a running agent only. \"now\" (default) delivers immediately, like a \
                            human typing mid-turn: a busy agent picks it up when its current turn \
                            ends. \"idle\" holds the message until the target finishes its turn, then \
                            delivers - use it when the message would be misread mid-task. Returns \
                            \"queued\" instead of \"delivered\" when it holds. A message held for a \
                            task with no running agent goes into the next agent's opening message \
                            either way.",
                        ),
                    )
                    .field(
                        "forEvaluation",
                        boolean().optional().describe(SEND_FOR_EVALUATION_PARAMETER),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        move |call| sender.clone().send(Arc::clone(&sending), call),
    );
    let (resumer, resuming) = (tools.clone(), Arc::clone(resolver));
    toolbox.add(
        Definition::new("kangentic_resume_task")
            .description(
                "Resume a task's PAUSED agent now, the way the owner's Resume button does, with your \
                message in its opening message. Use it when the owner asks you to wake a paused task or to \
                get a message to a paused agent now: kangentic_send_session_message only holds a message \
                for a paused agent, and opening the task resumes the agent without sending what is held. \
                Every message already held for the task rides the same opening message, once, and \
                kangentic_get_session_messages_sent then shows each as delivered_from_hold. The owner's \
                call only: from a Command Terminal, a client outside Kangentic, or a turn the owner \
                started. Another task's agent acting on its own is refused. Refused for a task in To Do or \
                Done, archived, in a paused workflow, or with no paused agent (one that never started or \
                ended: starting one is a kangentic_move_task). A column at its agent limit queues the \
                start and the answer says so. When the task's agent is already running, the message is \
                delivered to it as kangentic_send_session_message would. A remote project's agent resumes \
                on its host. Nothing is held when the call is refused.",
            )
            .arguments(
                object()
                    .field(
                        "taskId",
                        string().describe(
                            "Task ID (numeric display ID like \"42\" or full UUID) of the task whose \
                            paused agent to resume.",
                        ),
                    )
                    .field(
                        "message",
                        string().min(1).optional().describe(
                            "Optional message for the resumed agent, delivered VERBATIM in its opening \
                            message, after any message already held for the task. Write it as a prompt \
                            addressed to that agent, with enough context to act on alone.",
                        ),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        move |call| resumer.clone().resume(Arc::clone(&resuming), call),
    );
    let reading = Arc::clone(resolver);
    toolbox.add(
        Definition::new("kangentic_get_session_messages_sent")
            .description(
                "Read the log of messages sent INTO a session by another agent via \
                kangentic_send_session_message. This is the debugging counterpart to that tool: it answers \
                \"did my message actually go through?\" for every attempt, including the ones that never \
                produced a turn. Each entry records the caller, the exact message text, and a status: \
                \"delivered\" and \"queued\" produced a turn in the target's transcript; \"refused\" means \
                a guard rejected it (the `error` field says which - self-send, a target sitting at a \
                permission prompt, a session in another project, the hop-depth backstop, or the rate \
                limit); \"failed\" means delivery was attempted and threw, or a queued message's target \
                exited before it flushed, so whether a turn landed is genuinely unknown. A message sent \
                while the task had no running agent reads \"held\" (no session yet) until its next agent \
                got it (\"delivered_from_hold\", with that session) or the task moved to Done, To Do or \
                Backlog first (\"cleared\"). Each entry's `agent` says which of the task's agents it was \
                for: \"task\", or \"design\" for its Design agent, whose entries carry no session, so read \
                them by taskId. Provide either taskId (covers every session the task has had and its held \
                messages, which is usually what you want) or sessionId. Pass `project` to inspect a \
                different project.",
            )
            .arguments(
                object()
                    .field(
                        "taskId",
                        string().optional().describe(
                            "Task ID (numeric display ID like \"42\" or full UUID). Returns messages \
                            across ALL of the task's sessions, so a resumed or handed-off task still \
                            reports its full history.",
                        ),
                    )
                    .field(
                        "sessionId",
                        string().optional().describe(
                            "Kangentic session UUID (sessions.id), to scope to one session. Mutually \
                            exclusive with taskId.",
                        ),
                    )
                    .field(
                        "status",
                        one_of([
                            "delivered",
                            "queued",
                            "refused",
                            "failed",
                            "held",
                            "delivered_from_hold",
                            "cleared",
                        ])
                        .optional()
                        .describe(
                            "Only return attempts with this status. Use \"failed\" or \"refused\" to \
                            see just the ones that did not land cleanly, or \"held\" for the messages \
                            still waiting for the task's next agent.",
                        ),
                    )
                    .field(
                        "tail",
                        number()
                            .int()
                            .min(1)
                            .max(500)
                            .optional()
                            .describe("Return only the last N attempts (most recent). Default 100."),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        move |call| read_sent_messages(Arc::clone(&reading), call),
    );
}
