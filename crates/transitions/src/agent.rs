//! What this crate asks of an agent's adapter. `AgentAdapter` has far more, and its owner joins the two.
//!
//! A member that an adapter of the original may leave out has the answer of a missing one here.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_shared_types::{SubmissionContext, SubmissionContextType};
use serde::Deserialize;

/// Whether the agent's conversation shows what was sent.
pub type SubmissionVerifier = Rc<dyn Fn(SubmissionContext) -> LocalBoxFuture<'static, Result<bool, Caught>>>;

/// How a resumed conversation gets the message it opens on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ResumePromptDelivery {
    CommandLine,
    Typed,
    /// The CLI cannot resume.
    NoResume,
}

pub trait Agent {
    /// `resumePromptDelivery`
    fn resume_prompt_delivery(&self) -> ResumePromptDelivery;

    /// `freshPromptDelivery === 'typed'`: a new conversation's first message is typed too.
    fn types_fresh_prompt(&self) -> bool {
        false
    }

    /// `statedPermissionModeWinsOnResume`: a resume that names a mode runs in it.
    fn stated_permission_mode_wins_on_resume(&self) -> bool {
        false
    }

    /// `resumeKeepsSessionModel`: a resume ignores the model and effort it is given.
    fn resume_keeps_session_model(&self) -> bool {
        false
    }

    /// `canVerifySlashSubmission`: a slash command leaves a trace in the conversation.
    fn can_verify_slash_submission(&self) -> bool {
        true
    }

    /// `canEscalateOnVerificationFailure`: a restart may follow a command that was not confirmed.
    fn can_escalate_on_verification_failure(&self) -> bool {
        true
    }

    /// `requiresAgentSessionIdForVerification`
    fn requires_agent_session_id_for_verification(&self) -> bool {
        true
    }

    /// `getSubmissionVerifier`
    fn submission_verifier(&self, _kind: SubmissionContextType) -> Option<SubmissionVerifier> {
        None
    }
}
