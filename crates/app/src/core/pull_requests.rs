//! The messages of `registerSessionHandlers` that start no agent: a task's pull request, its checks, and what a person
//! sends to the task's agent: about them, about lines of a diff, or a saved prompt. With no agent that runs, that waits
//! for the next one.
//!
//! The rest of those messages is in `session_messages.rs`.

use std::rc::Rc;

use kangentic_agent_commands::MOVE_MESSAGE_MAX_CHARS;
use kangentic_agent_core::project_context::AppFiles;
use kangentic_agent_launch::board_prompts::{
    BOARD_PROMPT_SUBMIT_SOURCE, resolve_saved_prompt_message,
};
use kangentic_agent_launch::prompt::interpolate_task_template;
use kangentic_artifact_viewer::bridge::messages::tasks as messages;
use kangentic_automations::changes_comments::{ChangesComments, CommentProject};
use kangentic_automations::held_messages::{
    HoldOutcome, HoldTaskMessage, TaskSendTarget, task_send_target,
};
use kangentic_automations::turn_app::{PasteOptions, PromptVariables};
use kangentic_i18n::language;
use kangentic_ipc_handlers::register_all::messages::Answers;
use kangentic_ipc_helpers::app::Failure;
use kangentic_ipc_helpers::project_repos::ProjectRepos;
use kangentic_ipc_session_handlers::app::TaskWriteAnnouncer;
use kangentic_ipc_session_handlers::sessions::resolve_task_pull_request;
use kangentic_pr::agent_delivery::AgentDelivery;
use kangentic_pr::linking::PrLinks;
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_types::{BoardPromptSendResult, BoardPromptSendResultOutcome};

use super::design_store::outcome_of;

/// What answers them.
pub struct PullRequestMessages {
    pub links: PrLinks,
    pub agents: AgentDelivery,
    pub comments: ChangesComments,
    pub files: AppFiles,
    pub repos: ProjectRepos,
    pub announcer: TaskWriteAnnouncer,
    pub variables: Rc<dyn PromptVariables>,
}

impl PullRequestMessages {
    /// `sendBoardPromptToTask`. `send_board_prompt_to_task` of `agent-launch` is the same for a host with threads of its
    /// own, which the sessions here are not.
    async fn send_board_prompt(
        &self,
        asked: messages::SendBoardPrompt,
    ) -> Result<BoardPromptSendResult, Failure> {
        let project = self.repos.context(asked.project_id.as_deref())?;
        let is_there = |text: &String| !text.is_empty();
        let project_id = project.project_id.filter(is_there);
        let (project_id, path) = project_id
            .zip(project.project_path.filter(is_there))
            .ok_or_else(|| RefusalError::new("No project is open"))?;
        let message =
            resolve_saved_prompt_message(&self.files, &path, Some(&asked.prompt_id), language())?;
        let task = self
            .repos
            .of(Some(&project_id))?
            .tasks()
            .get_by_id(&asked.task_id)?;
        let task = task.ok_or_else(|| RefusalError::new("Task not found"))?;
        let (session_id, outcome) = match task_send_target(&*self.agents.sessions, &task.id) {
            TaskSendTarget::Hold {
                session_id,
                outcome,
            } => (session_id, outcome),
            TaskSendTarget::Paste { session_id } => {
                let variables = self.variables.for_task(&project_id, &task)?;
                let message = interpolate_task_template(&message, &variables);
                self.paste_prompt(&session_id, &message).await?;
                return Ok(BoardPromptSendResult {
                    outcome: BoardPromptSendResultOutcome::Sent,
                });
            }
        };
        // Its variables are filled in for the task as it is when its agent starts.
        let held = HoldTaskMessage {
            project_id,
            task_id: task.id,
            message,
            template: true,
            sent_to_session: session_id,
            ..HoldTaskMessage::default()
        };
        match self.comments.held.hold(&held, None)? {
            HoldOutcome::Refused { error } => Err(RefusalError::new(error).into()),
            HoldOutcome::Held { .. } => Ok(BoardPromptSendResult {
                outcome: outcome_of(outcome),
            }),
        }
    }

    /// The person picked the prompt from a menu, so it is their message. No agent of 0.74.0 has a check for a paste.
    async fn paste_prompt(&self, session_id: &str, message: &str) -> Result<(), Failure> {
        let options = PasteOptions {
            source: BOARD_PROMPT_SUBMIT_SOURCE.to_owned(),
            bracketed: true,
            is_from_person: true,
            ..PasteOptions::default()
        };
        let pasted = self
            .agents
            .terminal
            .submit(session_id, message, options)
            .await;
        pasted.map_err(|error| {
            let told = self.agents.paste_errors.sender_message(&*error);
            told.map_or(error, |told| RefusalError::new(told).into())
        })
    }
}

pub fn answer(to: &mut impl Answers, part: &Rc<PullRequestMessages>) {
    let this = Rc::clone(part);
    to.answer(move |page, asked: messages::ResolvePr| {
        let this = Rc::clone(&this);
        Box::pin(async move {
            let project = this.repos.context(asked.project_id.as_deref())?.project_id;
            let (links, task) = (&this.links, asked.task_id);
            resolve_task_pull_request(
                links,
                &this.announcer,
                Some(page),
                &task,
                project.as_deref(),
            )
            .await
        })
    });
    let this = Rc::clone(part);
    to.answer(move |_, asked: messages::ListPrChecks| {
        let this = Rc::clone(&this);
        Box::pin(async move {
            let project = asked.project_id.as_deref();
            Ok(this
                .links
                .list_task_pr_checks(&asked.task_id, project)
                .await?)
        })
    });
    let this = Rc::clone(part);
    to.answer(move |_, asked: messages::SendPrChecks| {
        let this = Rc::clone(&this);
        Box::pin(async move {
            let (task, project) = (&asked.task_id, asked.project_id.as_deref());
            let sending = this.agents.send_failed_pr_checks(
                &this.links,
                task,
                project,
                MOVE_MESSAGE_MAX_CHARS,
            );
            Ok(sending.await?)
        })
    });
    let this = Rc::clone(part);
    to.answer(move |_, asked: messages::SendChangesComment| {
        let this = Rc::clone(&this);
        Box::pin(async move {
            let project = this.repos.context(asked.project_id.as_deref())?;
            let ids = project
                .project_id
                .as_deref()
                .zip(project.project_path.as_deref());
            let project = ids.map(|(id, path)| CommentProject { id, path });
            this.comments
                .send(&asked.task_id, asked.input, project)
                .await
        })
    });
    let this = Rc::clone(part);
    to.answer(move |_, asked: messages::SendBoardPrompt| {
        let this = Rc::clone(&this);
        Box::pin(async move { this.send_board_prompt(asked).await })
    });
}
