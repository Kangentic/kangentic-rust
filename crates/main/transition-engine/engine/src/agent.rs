//! What this crate asks of an agent's adapter. `AgentAdapter` has far more, and its owner joins the two.
//!
//! A member that an adapter of the original may leave out has the answer of a missing one here.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::agent::cli_target::{CliPlace, SshCliPlace};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_shared_types::{
    ConversationGoneRefusal, ResumeTranscriptFacts, SessionStartReport, SessionUsage,
    StoredCliTarget, SubmissionContext, SubmissionContextType,
};
use serde::Deserialize;

/// Whether the agent's conversation shows what was sent.
pub type SubmissionVerifier =
    Rc<dyn Fn(SubmissionContext) -> LocalBoxFuture<'static, Result<bool, Caught>>>;

/// How a resumed conversation gets the message it opens on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ResumePromptDelivery {
    CommandLine,
    Typed,
    /// The CLI cannot resume.
    NoResume,
}

/// What an adapter answers after asking the disk, a host or a CLI. It borrows what it was asked with.
pub type Asked<'a, Answer> = LocalBoxFuture<'a, Result<Answer, Caught>>;

/// A conversation that may have gone on in a background session.
#[derive(Debug, Clone, Copy)]
pub struct BackgroundMove<'a> {
    pub cwd: &'a str,
    pub from_agent_session_id: &'a str,
    pub to_agent_session_id: &'a str,
    pub cli_target: Option<&'a StoredCliTarget>,
}

/// `runtime.statusFile`: what the agent's hooks write into the files of a session.
pub trait StatusFile {
    /// `None` for a status that is torn or has no numbers yet.
    fn parse_status(&self, status: &str) -> Option<SessionUsage>;

    /// Whether [`parse_session_start`](Self::parse_session_start) is there.
    fn reads_session_starts(&self) -> bool {
        false
    }

    /// `parseSessionStart`
    fn parse_session_start(&self, _hook_context: &str) -> Option<SessionStartReport> {
        None
    }

    /// `confirmsBackgroundMove`: whether the conversation moved, and was not copied. `None` for an agent that
    /// cannot tell.
    fn confirms_background_move<'a>(
        &'a self,
        _moved: BackgroundMove<'a>,
    ) -> Option<Asked<'a, bool>> {
        None
    }
}

/// A conversation that nobody found where it was.
#[derive(Debug, Clone, Copy)]
pub struct GoneConversation<'a> {
    pub agent_session_id: &'a str,
    pub reported_paths: &'a [String],
    pub cwd: &'a str,
    pub place: Option<&'a CliPlace>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversationProof {
    Gone,
    /// With the step that refused, when the agent names it.
    NotProven(Option<ConversationGoneRefusal>),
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

    /// `runtime.statusFile`
    fn status_file(&self) -> Option<&dyn StatusFile> {
        None
    }

    /// Whether `stopBackgroundSession` is there.
    fn stops_background_sessions(&self) -> bool {
        false
    }

    /// `resolveResumableSessionId`: the conversation a resume of this one opens. `None` for an agent without it.
    fn resolve_resumable_session_id<'a>(
        &'a self,
        _agent_session_id: &'a str,
        _cwd: &'a str,
        _place: Option<&'a CliPlace>,
    ) -> Option<Asked<'a, String>> {
        None
    }

    /// `locateSessionHistoryFile`: the file of a conversation.
    fn locate_session_history_file<'a>(
        &'a self,
        agent_session_id: &'a str,
        cwd: &'a str,
        place: Option<&'a CliPlace>,
        reported_path: Option<&'a str>,
    ) -> Asked<'a, Option<String>>;

    /// `locateResumeHistoryFile`: the file a resume in this folder would open. `None` for an agent that resumes from
    /// each place [`locate_session_history_file`](Self::locate_session_history_file) looks in.
    fn locate_resume_history_file<'a>(
        &'a self,
        _agent_session_id: &'a str,
        _cwd: &'a str,
        _place: Option<&'a CliPlace>,
    ) -> Option<Asked<'a, Option<String>>> {
        None
    }

    /// `onProjectRelocated`: takes what the agent keeps for a folder along to its new name. `None` for an agent that
    /// keeps nothing by folder.
    fn on_project_relocated<'a>(
        &'a self,
        _old_path: &'a str,
        _new_path: &'a str,
    ) -> Option<Asked<'a, ()>> {
        None
    }

    /// `proveConversationGone`. `None` for an agent that cannot prove it.
    fn prove_conversation_gone<'a>(
        &'a self,
        _conversation: GoneConversation<'a>,
    ) -> Option<Asked<'a, ConversationProof>> {
        None
    }

    /// `provesConversationGoneWithoutReportedPath`
    fn proves_conversation_gone_without_reported_path(&self) -> bool {
        false
    }

    /// `proveConversationGoneOnHost`. `None` for an agent that cannot prove it.
    fn prove_conversation_gone_on_host<'a>(
        &'a self,
        _agent_session_id: &'a str,
        _reported_host_paths: &'a [String],
        _place: &'a SshCliPlace,
    ) -> Option<Asked<'a, bool>> {
        None
    }

    /// `describeResumeTranscript`. `None` for an agent without it.
    fn describe_resume_transcript<'a>(
        &'a self,
        _transcript_path: &'a str,
        _cwd: &'a str,
        _place: Option<&'a CliPlace>,
    ) -> Option<Asked<'a, ResumeTranscriptFacts>> {
        None
    }
}
