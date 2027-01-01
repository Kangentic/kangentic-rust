//! What a tool does only after the user's yes, such as moving a task whose agent and worktree would go.

use kangentic_agent_launch::running_work::{ApprovalDeed, OwnerApproval};

use crate::error::ToolError;
use crate::request::context::CommandContext;

/// Who calls, and what a caller whose user cannot be asked tells them instead.
#[derive(Clone, Copy)]
pub(crate) struct DeedCaller<'a> {
    pub(crate) context: &'a dyn CommandContext,
    pub(crate) session_id: Option<&'a str>,
    pub(crate) otherwise: &'a str,
}

/// Comes back once the user's yes is in the conversation the call came from. Until then the error tells the agent what to
/// ask.
///
/// `describe` reads what would happen now. It runs again after the yes, because reading the answer takes seconds: what
/// would go then has to be what the user was told about, or they are asked again.
pub(crate) async fn owners_yes<Describing>(
    caller: DeedCaller<'_>,
    describe: impl Fn() -> Describing,
) -> Result<(), ToolError>
where
    Describing: Future<Output = Result<ApprovalDeed, ToolError>>,
{
    let deed = describe().await?;
    require_yes(caller, &deed).await?;
    let now = describe().await?;
    if now.key != deed.key {
        // The first question used the yes up, so this one is always a new question.
        require_yes(caller, &now).await?;
    }
    Ok(())
}

async fn require_yes(caller: DeedCaller<'_>, deed: &ApprovalDeed) -> Result<(), ToolError> {
    let approval = match caller.session_id.filter(|id| !id.is_empty()) {
        Some(session_id) => caller.context.deed_approval(session_id, deed).await?,
        None => OwnerApproval::Refused,
    };
    match approval {
        OwnerApproval::Approved => Ok(()),
        OwnerApproval::Unapproved { reply } => Err(ToolError::refused(reply)),
        OwnerApproval::Refused => Err(ToolError::refused(format!(
            "Nothing has changed. Only the user can decide this, and Kangentic cannot read their answer from this session. {} Do not retry this or work around it.",
            caller.otherwise
        ))),
    }
}
