//! What an agent's adapter is asked with, and what it answers.
//!
//! Each agent's crate has types of its own for these, with the fields that agent reads. The ones here hold
//! all of them, and the files beside this one turn them into the agent's own.

use std::pin::Pin;
use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_accounts::service::ResolvedAccount;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget, SshCliPlace};
use kangentic_agent_launch::answer::AnswerStreamEvent;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_shared_types::{
    AgentAccountKind, AgentCallUsage, ConversationGoneAnswer, ConversationGoneRefusal, Is, Number,
    OrUnknown, PermissionMode, ResolvedExecutionTarget, SessionUsagePatch, SubmissionContext,
    TranscriptEntry, TranscriptTurnUsage,
};

/// What an adapter answers after it asked the disk, a host or a CLI. It holds all it needs, so it may outlive
/// the call and run on any thread.
pub type Asked<Answer> = Pin<Box<dyn Future<Output = Result<Answer, Caught>> + Send>>;

/// The environment an agent starts with, or adds to a run.
pub type Variables = IndexMap<String, String>;

/// `SpawnCommandOptions`
#[derive(Debug, Clone)]
pub struct SpawnCommandOptions {
    pub agent_path: String,
    pub task_id: String,
    pub prompt: Option<String>,
    pub cwd: String,
    /// The database may hold a mode a newer version wrote.
    pub permission_mode: OrUnknown<PermissionMode>,
    pub project_root: Option<String>,
    pub session_id: Option<String>,
    pub resume: bool,
    pub non_interactive: bool,
    pub status_output_path: Option<String>,
    pub events_output_path: Option<String>,
    pub capture_prompt_text: bool,
    pub shell: Option<String>,
    pub mcp_server_enabled: Option<bool>,
    pub mcp_server_url: Option<String>,
    pub mcp_server_token: Option<String>,
    pub browser_automation_enabled: bool,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub launch_options: Option<IndexMap<String, bool>>,
    pub task_process_tag: Option<String>,
    pub pty_session_id: Option<String>,
    pub bypass_available: bool,
    pub keep_session_permission_mode: bool,
    pub read_only: bool,
    pub readable_directories: Vec<String>,
    pub system_prompt: Option<String>,
    /// `None` where the original has no list: an empty list allows no folder.
    pub edit_folders: Option<Vec<String>>,
    pub skip_bypass_warning: bool,
    pub execution_target: Option<ResolvedExecutionTarget>,
    pub cli_target: Option<CliTarget>,
    /// The account the session runs on. `None` for an agent that has none.
    pub account: Option<ResolvedAccount>,
    pub session_start_context: Option<String>,
}

impl SpawnCommandOptions {
    /// A start with nothing but what every one has.
    #[must_use]
    pub fn new(
        agent_path: impl Into<String>,
        task_id: impl Into<String>,
        cwd: impl Into<String>,
        permission_mode: PermissionMode,
    ) -> Self {
        Self {
            agent_path: agent_path.into(),
            task_id: task_id.into(),
            prompt: None,
            cwd: cwd.into(),
            permission_mode: permission_mode.into(),
            project_root: None,
            session_id: None,
            resume: false,
            non_interactive: false,
            status_output_path: None,
            events_output_path: None,
            capture_prompt_text: false,
            shell: None,
            mcp_server_enabled: None,
            mcp_server_url: None,
            mcp_server_token: None,
            browser_automation_enabled: false,
            model: None,
            effort: None,
            launch_options: None,
            task_process_tag: None,
            pty_session_id: None,
            bypass_available: false,
            keep_session_permission_mode: false,
            read_only: false,
            readable_directories: Vec::new(),
            system_prompt: None,
            edit_folders: None,
            skip_bypass_warning: false,
            execution_target: None,
            cli_target: None,
            account: None,
            session_start_context: None,
        }
    }

    /// The account, when it has a folder of its own.
    pub(super) fn folder_account(&self) -> Option<&ResolvedAccount> {
        let account = self.account.as_ref()?;
        (account.kind == AgentAccountKind::Folder).then_some(account)
    }

    /// The mode, for an agent whose crate takes only one it knows. Gemini, Droid, Warp and Aider give an unknown one
    /// the flags of their `default`, which are none. The others handle it before they ask.
    pub(super) fn known_permission_mode(&self) -> PermissionMode {
        self.permission_mode
            .known()
            .unwrap_or(PermissionMode::Default)
    }

    /// The error of an agent whose table of flags in the original has no entry for the mode, so that no command
    /// comes out. `flags` is the function that looks it up.
    pub(super) fn refuse_unknown_mode(&self, flags: &str) -> Result<(), Caught> {
        if self.permission_mode.known().is_some() {
            return Ok(());
        }
        let message = format!("{flags}(...) is not iterable (cannot read property undefined)");
        Err(Caught::named("TypeError", &message))
    }
}

/// A conversation, and where to look for it: the parameters most reads of the original start with.
#[derive(Debug, Clone, PartialEq)]
pub struct Conversation {
    pub agent_session_id: String,
    pub cwd: String,
    /// `None` on this computer.
    pub place: Option<CliPlace>,
    /// Where the agent itself said the conversation is.
    pub reported_path: Option<String>,
}

impl Conversation {
    #[must_use]
    pub fn new(agent_session_id: impl Into<String>, cwd: impl Into<String>) -> Self {
        Self {
            agent_session_id: agent_session_id.into(),
            cwd: cwd.into(),
            place: None,
            reported_path: None,
        }
    }
}

/// `ParsedTranscript`
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParsedTranscript {
    pub entries: Arc<Vec<TranscriptEntry>>,
    pub source_path: Option<String>,
    /// How far the agent's store reaches, where that is no file size.
    pub total_position: Option<Number>,
}

/// The part of a conversation to read, in bytes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindowRequest {
    pub start_byte: u64,
    pub max_bytes: u64,
    /// `attributedMessageIds`: the messages whose usage an earlier window counted. The answer has them back
    /// with its own added.
    pub attributed_message_ids: indexmap::IndexSet<String>,
}

/// `ParsedTranscriptWindow`
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParsedTranscriptWindow {
    pub entries: Vec<TranscriptEntry>,
    pub source_path: Option<String>,
    pub next_byte_offset: u64,
    pub total_bytes: u64,
    pub first_byte_offset: u64,
    pub end_byte: u64,
    pub attributed_message_ids: indexmap::IndexSet<String>,
}

/// A message the user typed while the agent worked, from its queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedUserMessage {
    pub text: String,
    pub ts: i64,
}

/// What a report on a finished run is made from. Any of it may be unknown.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RunTranscript {
    pub transcript_path: Option<String>,
    pub agent_session_id: Option<String>,
    pub cwd: Option<String>,
    pub place: Option<CliPlace>,
}

/// `SubagentUsageTurn`
#[derive(Debug, Clone, PartialEq)]
pub struct SubagentUsageTurn {
    pub turn_uuid: String,
    pub subagent_id: String,
    pub agent_type: Option<String>,
    pub spawn_depth: Option<Number>,
    pub parent_tool_use_id: Option<String>,
    pub ts: Option<Number>,
    pub model: Option<String>,
    pub usage: TranscriptTurnUsage,
}

/// `SubagentSpawnLink`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubagentSpawnLink {
    pub tool_use_id: String,
    pub turn_uuid: String,
}

/// `SubagentTranscriptSignature`
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SubagentTranscriptSignature {
    pub file_count: Number,
    pub total_size: Number,
    pub max_mtime_ms: Number,
}

/// `ParsedSubagentUsage`
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedSubagentUsage {
    pub directory_present: bool,
    pub complete: bool,
    pub source_path: String,
    pub turns: Vec<SubagentUsageTurn>,
    pub spawn_links: Vec<SubagentSpawnLink>,
}

/// `SettingsChangeSpec`
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SettingsChangeSpec {
    pub model: Option<String>,
    pub model_changed: bool,
    pub effort: Option<String>,
    pub effort_changed: bool,
}

/// A model as a command names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfiguredModel {
    pub id: String,
    pub display_name: String,
}

/// The app's MCP server, for an agent that looks things up while it answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Retrieval {
    pub url: String,
    pub token: String,
}

pub type OnAnswerEvent = Arc<dyn Fn(AnswerStreamEvent) + Send + Sync>;
pub type OnUsage = Arc<dyn Fn(AgentCallUsage) + Send + Sync>;

/// One question to an agent's CLI: the parameters and options of `summarize` and `answerFromContext`.
#[derive(Clone, Default)]
pub struct AnswerRequest {
    pub prompt: String,
    pub cli_path: String,
    pub cwd: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// `answerFromContext` only.
    pub retrieval: Option<Retrieval>,
    /// `answerFromContext` only.
    pub on_event: Option<OnAnswerEvent>,
    pub on_usage: Option<OnUsage>,
    pub run_directory: Option<String>,
    pub account_env: Variables,
}

/// `AnswerSessionInput`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnswerSessionInput {
    pub cli_path: String,
    pub cwd: String,
    pub run_directory: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub retrieval: Option<Retrieval>,
    pub account_env: Variables,
}

/// The parameters of `proveConversationGone`.
#[derive(Debug, Clone, PartialEq)]
pub struct GoneConversation {
    pub agent_session_id: String,
    pub reported_paths: Vec<String>,
    pub cwd: String,
    pub place: Option<CliPlace>,
}

/// The parameters of `proveConversationGoneOnHost`.
#[derive(Debug, Clone, PartialEq)]
pub struct GoneConversationOnHost {
    pub agent_session_id: String,
    pub reported_host_paths: Vec<String>,
    pub place: SshCliPlace,
}

/// `boolean | ConversationGoneAnswer`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversationProof {
    Gone,
    /// With the step that refused, when the agent names it.
    NotProven(Option<ConversationGoneRefusal>),
}

impl From<bool> for ConversationProof {
    fn from(is_gone: bool) -> Self {
        if is_gone {
            Self::Gone
        } else {
            Self::NotProven(None)
        }
    }
}

impl From<ConversationGoneAnswer> for ConversationProof {
    fn from(answer: ConversationGoneAnswer) -> Self {
        match answer {
            ConversationGoneAnswer::Gone { gone: Is } => Self::Gone,
            ConversationGoneAnswer::NotGone { refused_by, .. } => Self::NotProven(Some(refused_by)),
        }
    }
}

/// The parameters of `stopBackgroundSession`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundSession {
    pub agent_session_id: String,
    pub cli_path: String,
    pub env: Option<Variables>,
}

/// `SessionContext`, for an adapter that reads a session's usage beside its terminal.
pub struct SessionAttachRequest {
    pub session_id: String,
    /// Adds to the session's usage, for as long as the session has a row. An adapter calls it from any thread.
    pub apply_usage: Arc<dyn Fn(SessionUsagePatch) + Send + Sync>,
    /// The terminal ran already, on a host this computer connected to again.
    pub taking_back: bool,
}

/// `SessionAttachment`: dropping it is its `dispose()`.
pub type SessionAttachment = Box<dyn Send>;

/// `SubmissionVerifier`: whether the agent's conversation shows what was sent.
pub type SubmissionVerifier = Arc<dyn Fn(SubmissionContext) -> Asked<bool> + Send + Sync>;

/// `HungTurnSpec`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HungTurnSpec {
    pub quiet_limit_ms: u64,
    pub interrupt_keys: &'static str,
}

/// How a prompt reaches an agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptDelivery {
    CommandLine,
    Typed,
    /// `no-resume`: the CLI cannot resume. No fresh prompt has it.
    NoResume,
}

impl PromptDelivery {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CommandLine => "command-line",
            Self::Typed => "typed",
            Self::NoResume => "no-resume",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A conversation that is taken for gone is started anew, so only a plain yes may say so.
    #[test]
    fn a_conversation_is_gone_only_after_a_yes() {
        assert_eq!(ConversationProof::from(true), ConversationProof::Gone);
        let unproven = ConversationProof::from(false);
        assert_eq!(unproven, ConversationProof::NotProven(None));
        let gone = ConversationGoneAnswer::Gone { gone: Is };
        assert_eq!(ConversationProof::from(gone), ConversationProof::Gone);
        let refused_by = ConversationGoneRefusal::NoPath;
        let kept = ConversationGoneAnswer::NotGone {
            gone: Is,
            refused_by,
        };
        let unproven = ConversationProof::NotProven(Some(ConversationGoneRefusal::NoPath));
        assert_eq!(ConversationProof::from(kept), unproven);
    }
}
