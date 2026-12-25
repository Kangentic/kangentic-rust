//! The messages of `registerSessionHandlers` that start no agent: a task's pull request, its checks, and what a person
//! sends to the task's agent: about them, about lines of a diff, or a saved prompt. With no agent that runs, that waits
//! for the next one.

use std::rc::Rc;

use kangentic_agent_core::project_context::AppFiles;
use kangentic_agent_launch::board_prompts::resolve_saved_prompt_message;
use kangentic_app_messages::register_all::messages::Answers;
use kangentic_app_messages_sessions::app::TaskWriteAnnouncer;
use kangentic_app_messages_sessions::sessions::resolve_task_pull_request;
use kangentic_app_services::app::Failure;
use kangentic_app_services::project_repos::ProjectRepos;
use kangentic_artifact_viewer::bridge::messages::tasks as messages;
use kangentic_automations::changes_comments::{ChangesComments, CommentProject};
use kangentic_automations::held_messages::{HoldOutcome, HoldTaskMessage, TaskSendTarget, task_send_target};
use kangentic_i18n::language;
use kangentic_pull_requests::agent_delivery::AgentDelivery;
use kangentic_pull_requests::linking::PrLinks;
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_types::{
    BoardPromptSendResult, BoardPromptSendResultOutcome, ChangesCommentResultOutcome,
};
use kangentic_tool_commands::MOVE_MESSAGE_MAX_CHARS;

use super::no_agents::NO_SESSION;

/// What answers them.
pub struct PullRequestMessages {
    pub links: PrLinks,
    pub agents: AgentDelivery,
    pub comments: ChangesComments,
    pub files: AppFiles,
    pub repos: ProjectRepos,
    pub announcer: TaskWriteAnnouncer,
}

impl PullRequestMessages {
    /// `sendBoardPromptToTask` as far as it goes without a session. `send_board_prompt_to_task` of `agent-launch` has the
    /// paste too, and takes a host that knows every variable of a prompt.
    fn send_board_prompt(&self, asked: &messages::SendBoardPrompt) -> Result<BoardPromptSendResult, Failure> {
        let project = self.repos.context(asked.project_id.as_deref())?;
        let is_there = |text: &String| !text.is_empty();
        let project_id = project.project_id.filter(is_there);
        let (project_id, path) = project_id
            .zip(project.project_path.filter(is_there))
            .ok_or_else(|| RefusalError::new("No project is open"))?;
        let message = resolve_saved_prompt_message(&self.files, &path, Some(&asked.prompt_id), language())?;
        let task = self
            .repos
            .of(Some(&project_id))?
            .tasks()
            .get_by_id(&asked.task_id)?;
        let task = task.ok_or_else(|| RefusalError::new("Task not found"))?;
        let TaskSendTarget::Hold { session_id, outcome } = task_send_target(&*self.agents.sessions, &task.id)
        else {
            return Err(NO_SESSION.into());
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
                outcome: match outcome {
                    ChangesCommentResultOutcome::Sent => BoardPromptSendResultOutcome::Sent,
                    ChangesCommentResultOutcome::Held => BoardPromptSendResultOutcome::Held,
                },
            }),
        }
    }
}

pub fn answer(to: &mut impl Answers, part: &Rc<PullRequestMessages>) {
    let this = Rc::clone(part);
    to.answer(move |page, asked: messages::ResolvePr| {
        let this = Rc::clone(&this);
        Box::pin(async move {
            let project = this.repos.context(asked.project_id.as_deref())?.project_id;
            let (links, task) = (&this.links, asked.task_id);
            resolve_task_pull_request(links, &this.announcer, Some(page), &task, project.as_deref()).await
        })
    });
    let this = Rc::clone(part);
    to.answer(move |_, asked: messages::ListPrChecks| {
        let this = Rc::clone(&this);
        Box::pin(async move {
            let project = asked.project_id.as_deref();
            Ok(this.links.list_task_pr_checks(&asked.task_id, project).await?)
        })
    });
    let this = Rc::clone(part);
    to.answer(move |_, asked: messages::SendPrChecks| {
        let this = Rc::clone(&this);
        Box::pin(async move {
            let (task, project) = (&asked.task_id, asked.project_id.as_deref());
            let sending =
                this.agents
                    .send_failed_pr_checks(&this.links, task, project, MOVE_MESSAGE_MAX_CHARS);
            Ok(sending.await?)
        })
    });
    let this = Rc::clone(part);
    to.answer(move |_, asked: messages::SendChangesComment| {
        let this = Rc::clone(&this);
        Box::pin(async move {
            let project = this.repos.context(asked.project_id.as_deref())?;
            let ids = project.project_id.as_deref().zip(project.project_path.as_deref());
            let project = ids.map(|(id, path)| CommentProject { id, path });
            this.comments.send(&asked.task_id, asked.input, project).await
        })
    });
    let this = Rc::clone(part);
    to.answer(move |_, asked: messages::SendBoardPrompt| {
        Box::pin(std::future::ready(this.send_board_prompt(&asked)))
    });
}
