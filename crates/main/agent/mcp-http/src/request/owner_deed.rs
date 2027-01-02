//! What a tool does only after the user's yes, such as moving a task whose agent and worktree would go, or deleting a
//! project.

use kangentic_agent_launch::running_work::{ApprovalDeed, OwnerApproval};

use crate::error::ToolError;
use crate::request::context::CommandContext;

/// What an agent tells its user when it may not do something that the user can.
pub(crate) const IN_THE_LEFT_PANEL: &str = "Tell them they can do it in Kangentic's left panel.";

/// `1 task`, `2 tasks`
pub(crate) fn counted(count: usize, noun: &str) -> String {
    let ending = if count == 1 { "" } else { "s" };
    format!("{count} {noun}{ending}")
}

/// How a deed ended that looks at everything once more before it acts.
#[derive(Debug, Clone, PartialEq)]
pub enum Acted<Done> {
    Done(Done),
    /// Something changed since the user's yes, and nothing was done. This is what would happen now.
    Changed(ApprovalDeed),
}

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

/// Does a deed after the user's yes, for one that runs on the thread of the sessions. `act` is given the key of what the
/// user agreed to. It looks at everything again and acts in one go, so that nothing can start in between.
pub(crate) async fn with_owners_yes<Done, Acting>(
    caller: DeedCaller<'_>,
    first: ApprovalDeed,
    act: impl Fn(String) -> Acting,
) -> Result<Done, ToolError>
where
    Acting: Future<Output = Result<Acted<Done>, ToolError>>,
{
    let mut deed = first;
    loop {
        // The first question used the yes up, so a second one is always a new question.
        require_yes(caller, &deed).await?;
        match act(deed.key).await? {
            Acted::Done(done) => return Ok(done),
            Acted::Changed(now) => deed = now,
        }
    }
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

/// The judge goes by the words of the question. One it does not know could never be approved, and a test that makes the
/// user's yes up would not notice.
#[cfg(test)]
#[track_caller]
pub(crate) fn assert_a_yes_is_enough(deed: &ApprovalDeed) {
    use kangentic_agent_common::agent::prompt::agent_reply::OwnerReply;
    use kangentic_agent_launch::running_work::{ReplyVerdict, judge_deed_replies};

    let shown = deed.question.clone();
    let picked = OwnerReply::Answer {
        text: "Yes".to_owned(),
        question: shown.clone(),
        shown: shown.clone(),
    };
    let typed = OwnerReply::Message {
        text: "yes".to_owned(),
        shown,
    };
    for reply in [picked, typed] {
        let verdict = judge_deed_replies(std::slice::from_ref(&reply), deed);
        assert_eq!(verdict, ReplyVerdict::Approved, "{reply:?}");
    }
}
