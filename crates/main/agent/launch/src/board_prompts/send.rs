//! Sends a saved prompt to an agent that runs, or holds it for the next agent of a task.

use std::error::Error;
use std::future::Future;

use kangentic_i18n::Locale;
use kangentic_shared_content::board::prompts::resolve_board_prompts;
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_domain::sessions::is_command_terminal_session;
use kangentic_shared_types::{BoardPromptSendResult, BoardPromptSendResultOutcome, Session, Task};
use thiserror::Error;

use super::store::{PromptFilesHost, read_project_prompt_files};
use super::template::{
    PromptVarsHost, VarsFailure, interpolate_prompt_for_task, interpolate_prompt_without_task,
};

/// What a paste of a saved prompt gives as its source.
pub const BOARD_PROMPT_SUBMIT_SOURCE: &str = "board-prompt";

/// Where a message to the agent of a task goes now: `TaskSendTarget`.
#[derive(Debug, Clone, PartialEq)]
pub enum TaskSendTarget {
    Paste {
        session_id: String,
    },
    Hold {
        /// The live session it waits for.
        session_id: Option<String>,
        outcome: BoardPromptSendResultOutcome,
    },
}

/// A saved prompt to hold. Its variables are still in it, for the agent that gets it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeldPrompt<'a> {
    pub project_id: &'a str,
    pub task_id: &'a str,
    pub message: &'a str,
    pub sent_to_session: Option<&'a str>,
}

/// Why a paste did not get through.
#[derive(Debug)]
pub enum PasteFailure<Failure> {
    /// The paste engine gave up: `PasteSubmitError`, with what `translatePasteSubmitError` says of it.
    Submit {
        message: String,
        cause: Failure,
    },
    Other(Failure),
}

/// The project a call is for: `resolveProjectContext`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectContext {
    pub project_id: Option<String>,
    pub project_path: Option<String>,
}

/// What a send needs from the rest of the app.
pub trait PromptSendHost:
    PromptFilesHost<Failure: Error + Send + Sync + 'static> + PromptVarsHost + Sync
{
    /// The language of the app. A starter goes out in it, because the user picked it as their own message.
    fn locale(&self) -> Locale;

    /// The project with this id, or the open one without an id.
    fn project_context(&self, project_id: Option<&str>) -> ProjectContext;

    /// # Errors
    /// When the database of the project cannot be read.
    fn task(&self, project_id: &str, task_id: &str) -> Result<Option<Task>, Self::Failure>;

    /// `taskSendTarget`
    fn send_target(&self, task_id: &str) -> TaskSendTarget;

    /// `holdTaskMessage` of a template. The inner error is its refusal, in words for the user.
    ///
    /// # Errors
    /// When the message cannot be stored.
    fn hold(&self, prompt: HeldPrompt<'_>) -> Result<Result<(), String>, Self::Failure>;

    fn session(&self, session_id: &str) -> Option<Session>;

    /// Whether the terminal takes input, and its agent has shown that it started.
    fn is_agent_ready(&self, session_id: &str) -> bool;

    /// `terminalSubmit.submitContent`, as a bracketed paste from a person with the source
    /// [`BOARD_PROMPT_SUBMIT_SOURCE`] and the `paste` verifier of the session's agent.
    fn paste(
        &self,
        session_id: &str,
        message: &str,
    ) -> impl Future<Output = Result<(), PasteFailure<Self::Failure>>> + Send;
}

/// A prompt that was not sent.
#[derive(Debug, Error)]
pub enum PromptSendError<Failure: Error + 'static> {
    #[error(transparent)]
    Refused(#[from] RefusalError),
    #[error(transparent)]
    Failed(Failure),
    /// What a variable stands for cannot be read.
    #[error(transparent)]
    Vars(VarsFailure),
}

fn refused(message: &str) -> RefusalError {
    RefusalError::new(message)
}

/// The message of a saved prompt or a starter, with its variables still in it and every line end a `\n`.
///
/// # Errors
/// When no prompt was picked, or it is no longer saved.
pub fn resolve_saved_prompt_message(
    host: &impl PromptFilesHost,
    project_path: &str,
    prompt_id: Option<&str>,
    locale: Locale,
) -> Result<String, RefusalError> {
    let prompt_id = prompt_id
        .filter(|id| !id.is_empty())
        .ok_or_else(|| refused("Pick a saved prompt."))?;
    let prompts = resolve_board_prompts(&read_project_prompt_files(host, project_path), locale);
    let prompt = prompts
        .into_iter()
        .find(|prompt| prompt.id == prompt_id)
        .ok_or_else(|| refused("That prompt is no longer saved in this project."))?;
    Ok(prompt.body.replace("\r\n", "\n").replace('\r', "\n"))
}

async fn paste_into_agent<Host: PromptSendHost>(
    host: &Host,
    session_id: &str,
    message: &str,
) -> Result<BoardPromptSendResult, PromptSendError<Host::Failure>> {
    match host.paste(session_id, message).await {
        Ok(()) => Ok(BoardPromptSendResult {
            outcome: BoardPromptSendResultOutcome::Sent,
        }),
        Err(PasteFailure::Submit { message, cause }) => {
            Err(RefusalError::with_cause(message, cause).into())
        }
        Err(PasteFailure::Other(failure)) => Err(PromptSendError::Failed(failure)),
    }
}

/// Sends a saved prompt to the agent of a task, or holds it for the task's next one.
///
/// # Errors
/// A refusal says why, in words for the user.
pub async fn send_board_prompt_to_task<Host: PromptSendHost>(
    host: &Host,
    task_id: &str,
    prompt_id: &str,
    project_id: Option<&str>,
) -> Result<BoardPromptSendResult, PromptSendError<Host::Failure>> {
    let context = host.project_context(project_id);
    let filled = |text: Option<String>| text.filter(|text| !text.is_empty());
    let (Some(project_id), Some(project_path)) =
        (filled(context.project_id), filled(context.project_path))
    else {
        return Err(refused("No project is open").into());
    };
    let message =
        resolve_saved_prompt_message(host, &project_path, Some(prompt_id), host.locale())?;
    let task = host
        .task(&project_id, task_id)
        .map_err(PromptSendError::Failed)?
        .ok_or_else(|| refused("Task not found"))?;
    match host.send_target(task_id) {
        TaskSendTarget::Hold {
            session_id,
            outcome,
        } => {
            let prompt = HeldPrompt {
                project_id: &project_id,
                task_id,
                message: &message,
                sent_to_session: session_id.as_deref(),
            };
            let held = host.hold(prompt).map_err(PromptSendError::Failed)?;
            held.map_err(RefusalError::new)?;
            Ok(BoardPromptSendResult { outcome })
        }
        TaskSendTarget::Paste { session_id } => {
            let message = interpolate_prompt_for_task(host, &project_id, &task, &message)
                .map_err(PromptSendError::Vars)?;
            paste_into_agent(host, &session_id, &message).await
        }
    }
}

/// Sends a saved prompt to a Command Terminal that runs. It is never held, because a terminal has no task.
///
/// # Errors
/// A refusal says why, in words for the user.
pub async fn send_board_prompt_to_command_terminal<Host: PromptSendHost>(
    host: &Host,
    session_id: Option<&str>,
    prompt_id: Option<&str>,
) -> Result<BoardPromptSendResult, PromptSendError<Host::Failure>> {
    // The terminal's own project, because its panel can be in a window beside another project's board.
    let terminal = session_id
        .and_then(|id| host.session(id))
        .filter(|session| is_command_terminal_session(session) && !session.project_id.is_empty())
        .and_then(|session| {
            let project_path = host.project_context(Some(&session.project_id)).project_path;
            Some((session.id, project_path.filter(|path| !path.is_empty())?))
        });
    let Some((session_id, project_path)) = terminal else {
        return Err(refused("That Command Terminal is no longer running.").into());
    };
    let message = resolve_saved_prompt_message(host, &project_path, prompt_id, host.locale())?;
    if !host.is_agent_ready(&session_id) {
        return Err(
            refused("That Command Terminal is still starting. Try again in a moment.").into(),
        );
    }
    paste_into_agent(
        host,
        &session_id,
        &interpolate_prompt_without_task(&message),
    )
    .await
}
