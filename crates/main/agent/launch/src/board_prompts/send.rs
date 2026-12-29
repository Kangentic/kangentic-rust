//! A saved prompt on its way to an agent.

use kangentic_i18n::Locale;
use kangentic_shared_content::board::prompts::resolve_board_prompts;
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_types::BoardPromptSendResultOutcome;

use super::store::{PromptFilesHost, read_project_prompt_files};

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
