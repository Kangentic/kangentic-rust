//! What the app asks of any agent. Each agent's own crate has the work, and a file here joins it to the trait.
//!
//! - A member the original leaves out answers `None` here, and its [`Feature`] is not in the agent's
//!   [`AgentFacts`]. Ask the facts, as the original asks `if (adapter.x)`, wherever the two kinds of "none"
//!   differ: a method that is missing, and one that found nothing.
//! - An [`Asked`] answer reads the disk on a thread made for that. Every other method answers at once, and the
//!   four that touch the disk as they do say "It blocks".

use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::artifact_publishing::ArtifactPublishing;
use kangentic_agent_common::agent::cli::agent_detector::{AgentInfo, DetectOptions};
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_common::agent::prompt::answer_session::AnswerSession;
use kangentic_agent_launch::accounts::AgentAccountSupport;
use kangentic_agent_launch::conversation::{
    CallWindow, TranscriptPageRead, TranscriptPageReadRequest,
};
use kangentic_agent_launch::launch::{CreateSessionRequest, FreshLaunch};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_error_reporting::user_configuration_error::UserSetupMatch;
use kangentic_shared_types::{
    AgentCapabilities, AgentExecutionServer, AgentLaunchOptionInfo, AgentLiveTelemetryUnsupported,
    AgentRemoteExecutionInfo, AgentStartupScreen, Number, RemoteResumeSeed, RemoteServerStatus,
    RendererChoiceSource, ResolvedExecutionTarget, ResumeTranscriptFacts, SessionIdCreation,
    SessionUsagePatch, SpawnFolderTrust, SpawnHookTrust, SpawnPluginMajor, StartupScreenFacts,
    StoredCliTarget, SubmissionContextType, TranscriptToolCounts, TranscriptUsage,
};

#[macro_use]
mod convert;

pub mod aider;
pub mod antigravity;
pub mod claude;
pub mod codex;
pub mod copilot;
pub mod cursor;
pub mod droid;
mod errors;
mod facts;
pub mod gemini;
pub mod goose;
pub mod grok;
pub mod kilo;
pub mod kimi;
pub mod ollama;
pub mod opencode;
pub mod qwen;
mod run;
mod types;
pub mod warp;

pub use facts::{AgentFacts, Feature};
pub(crate) use run::unblocked;
pub use types::{
    AnswerRequest, AnswerSessionInput, Asked, BackgroundSession, ConfiguredModel, Conversation,
    ConversationProof, GoneConversation, GoneConversationOnHost, HungTurnSpec, OnAnswerEvent,
    OnUsage, ParsedSubagentUsage, ParsedTranscript, ParsedTranscriptWindow, PromptDelivery,
    QueuedUserMessage, Retrieval, RunTranscript, SessionAttachRequest, SessionAttachment,
    SettingsChangeSpec, SpawnCommandOptions, SubagentSpawnLink, SubagentTranscriptSignature,
    SubagentUsageTurn, SubmissionVerifier, Variables, WindowRequest,
};

/// `remoteExecution`: running on a server of the agent's own.
pub trait RemoteExecution: Send + Sync {
    fn info(&self) -> AgentRemoteExecutionInfo;
    fn probe_server(&self, server: AgentExecutionServer) -> Asked<RemoteServerStatus>;
    /// The server each folder's sessions run on.
    fn known_targets(&self) -> Vec<(String, ResolvedExecutionTarget)>;
    fn adopt_targets(&self, targets: Vec<(String, ResolvedExecutionTarget)>);
}

/// Hears that an agent's models or levels changed.
pub type CapabilitiesListener = Arc<dyn Fn() + Send + Sync>;

/// `AgentAdapter`
pub trait AgentAdapter: Send + Sync + 'static {
    fn facts(&self) -> &AgentFacts;

    fn has(&self, feature: Feature) -> bool {
        self.facts().has(feature)
    }

    fn name(&self) -> &'static str {
        self.facts().name
    }

    /// `launchOptions`, in the language of the app now. Empty for an agent without any.
    fn launch_options(&self) -> Vec<AgentLaunchOptionInfo> {
        Vec::new()
    }

    /// `liveTelemetryUnsupported`, in the language of the app now.
    fn live_telemetry_unsupported(&self) -> Option<AgentLiveTelemetryUnsupported> {
        None
    }

    // Finding the CLI and what it can do.

    fn detect(&self, override_path: Option<&str>, options: DetectOptions) -> Asked<Arc<AgentInfo>>;

    fn invalidate_detection_cache(&self);

    fn discover_capabilities(
        &self,
        cli_path: &str,
        force_refresh: bool,
    ) -> Asked<AgentCapabilities>;

    /// `onCapabilitiesChanged`
    fn on_capabilities_changed(&self, _listener: CapabilitiesListener) {}

    /// `probeAuth`. The answer is `None` when nobody can tell.
    fn probe_auth(&self, _cli_path: &str) -> Option<Asked<Option<bool>>> {
        None
    }

    fn remote_execution(&self) -> Option<&dyn RemoteExecution> {
        None
    }

    fn accounts(&self) -> Option<AgentAccountSupport> {
        None
    }

    fn artifact_publishing(&self) -> Option<Arc<dyn ArtifactPublishing>> {
        None
    }

    // Starting it.

    /// Runs before every [`build_command`](Self::build_command), which reads what it found.
    fn ensure_trust(&self, working_directory: &str, place: Option<&CliPlace>) -> Asked<()>;

    /// `firstPromptMayBeTyped(options)`: `false` also for an agent without it.
    fn first_prompt_may_be_typed(&self, _options: &SpawnCommandOptions) -> bool {
        false
    }

    /// Where this launch's choice of terminal renderer came from, for an agent with more than one. Asked with the
    /// options the command is built from. A start that stalled reports it, because a renderer that was taken for
    /// another one stalls every start.
    fn renderer_choice_source(
        &self,
        _options: &SpawnCommandOptions,
    ) -> Option<RendererChoiceSource> {
        None
    }

    /// `resumeKeepsSessionModel`: a resume ignores the model and effort it is given.
    fn resume_keeps_session_model(&self) -> bool {
        false
    }

    /// `createSessionId`
    fn create_session_id(
        &self,
        _request: CreateSessionRequest,
    ) -> Option<Asked<SessionIdCreation>> {
        None
    }

    /// `abandonFreshSession`
    fn abandon_fresh_session(
        &self,
        _session_id: &str,
        _execution_target: &ResolvedExecutionTarget,
    ) {
    }

    /// `reportsLaunchSessionId(launch)`: `false` also for an agent without it.
    fn reports_launch_session_id(&self, _launch: &FreshLaunch) -> bool {
        false
    }

    /// `kangenticMcpBlockedReason`: why a session there would not get the app's tools, for the user.
    fn kangentic_mcp_blocked_reason(
        &self,
        _working_directory: &str,
        _place: Option<&CliPlace>,
    ) -> Option<String> {
        None
    }

    /// `buildCommand`. It blocks: most agents write a config file as they do.
    fn build_command(&self, options: &SpawnCommandOptions) -> Result<String, Caught>;

    /// `buildEnv`. It blocks.
    fn build_env(&self, _options: &SpawnCommandOptions) -> Result<Option<Variables>, Caught> {
        Ok(None)
    }

    /// `removeHooks`. It blocks. With no session it lets go of every session of the folder.
    fn remove_hooks(&self, _directory: &str, _session_id: Option<&str>) {}

    /// `takeSpawnHookTrust`: answers once for each start, as the two below.
    fn take_spawn_hook_trust(&self, _session_id: &str) -> Option<SpawnHookTrust> {
        None
    }

    fn take_spawn_folder_trust(&self, _session_id: &str) -> Option<SpawnFolderTrust> {
        None
    }

    fn take_spawn_plugin_major(&self, _session_id: &str) -> Option<SpawnPluginMajor> {
        None
    }

    /// `remoteSessionFiles`: the files of the session's folder that an SSH host needs beside the usual ones.
    fn remote_session_files(&self) -> &'static [&'static str] {
        &[]
    }

    /// `remoteResumeSeed`: the folder an SSH host copies before the agent resumes there. It blocks.
    fn remote_resume_seed(
        &self,
        _agent_session_id: &str,
        _cli_target: &StoredCliTarget,
        _session_directory: &str,
    ) -> Option<RemoteResumeSeed> {
        None
    }

    // Reading its terminal.

    fn detect_first_output(&self, data: &str) -> bool;

    /// `configuredModelFromCommand`
    fn configured_model_from_command(&self, _command: &str) -> Option<ConfiguredModel> {
        None
    }

    fn model_display_name(&self, _model_id: &str) -> Option<String> {
        None
    }

    /// `describeStartupFailure`. No agent reads the exit code the original passes along.
    fn describe_startup_failure(&self, _final_output: &str) -> Option<String> {
        None
    }

    fn identify_user_setup_failure(&self, _final_output: &str) -> Option<UserSetupMatch> {
        None
    }

    fn names_missing_conversation(&self, _final_output: &str, _agent_session_id: &str) -> bool {
        false
    }

    fn names_startup_screen(&self, _final_output: &str) -> Option<AgentStartupScreen> {
        None
    }

    /// `startupScreenWaitsOnUser`. `None` for an agent without it.
    fn startup_screen_waits_on_user(
        &self,
        _screen: AgentStartupScreen,
        _facts: &StartupScreenFacts,
    ) -> Option<bool> {
        None
    }

    fn prompt_holding_keys(&self, _screen: &str) -> Option<&'static str> {
        None
    }

    fn usage_from_output(&self, _data: &str) -> Option<SessionUsagePatch> {
        None
    }

    /// `attachSession`. Dropping the answer ends it.
    fn attach_session(&self, _request: SessionAttachRequest) -> Option<SessionAttachment> {
        None
    }

    // Talking to it.

    /// `mayApprovePlanTool`: `false` also for an agent without it.
    fn may_approve_plan_tool(&self, _tool_name: &str) -> bool {
        false
    }

    /// `getSubmissionVerifier`
    fn submission_verifier(&self, _kind: SubmissionContextType) -> Option<SubmissionVerifier> {
        None
    }

    /// `getInjectionSequence`: the slash commands that change a live session's model and effort.
    fn injection_sequence(&self, _change: &SettingsChangeSpec) -> Option<Vec<String>> {
        None
    }

    /// `consoleCloseIsGraceful(platform)`: `false` also for an agent without it.
    fn console_close_is_graceful(&self, _platform: Platform) -> bool {
        false
    }

    // Finding its conversations.

    /// `locateSessionHistoryFile`
    fn locate_session_history_file(&self, conversation: Conversation) -> Asked<Option<String>>;

    fn locate_resume_history_file(
        &self,
        _conversation: Conversation,
    ) -> Option<Asked<Option<String>>> {
        None
    }

    fn running_home_may_hold_conversation(
        &self,
        _agent_session_id: &str,
        _place: Option<&CliPlace>,
    ) -> Option<Asked<bool>> {
        None
    }

    fn stop_background_session(&self, _session: BackgroundSession) -> Option<Asked<bool>> {
        None
    }

    fn decline_external_instruction_imports(&self, _project_root: &str) -> Option<Asked<()>> {
        None
    }

    fn background_session_of(&self, _conversation: Conversation) -> Option<Asked<Option<String>>> {
        None
    }

    fn resolve_resumable_session_id(&self, _conversation: Conversation) -> Option<Asked<String>> {
        None
    }

    fn prove_conversation_gone(
        &self,
        _conversation: GoneConversation,
    ) -> Option<Asked<ConversationProof>> {
        None
    }

    fn prove_conversation_gone_on_host(
        &self,
        _conversation: GoneConversationOnHost,
    ) -> Option<Asked<bool>> {
        None
    }

    fn describe_resume_transcript(
        &self,
        _transcript_path: &str,
        _cwd: &str,
        _place: Option<&CliPlace>,
    ) -> Option<Asked<ResumeTranscriptFacts>> {
        None
    }

    // Reading its conversations.

    fn parse_transcript(&self, _conversation: Conversation) -> Option<Asked<ParsedTranscript>> {
        None
    }

    fn parse_transcript_window(
        &self,
        _conversation: Conversation,
        _window: WindowRequest,
    ) -> Option<Asked<ParsedTranscriptWindow>> {
        None
    }

    fn read_queued_user_messages(
        &self,
        _conversation: Conversation,
        _start_byte: u64,
    ) -> Option<Asked<Option<Vec<QueuedUserMessage>>>> {
        None
    }

    fn read_transcript_page(
        &self,
        _conversation: Conversation,
        _request: TranscriptPageReadRequest,
    ) -> Option<Asked<TranscriptPageRead>> {
        None
    }

    /// `statSubagentTranscripts`. It blocks.
    fn stat_subagent_transcripts(
        &self,
        _conversation: &Conversation,
    ) -> Option<SubagentTranscriptSignature> {
        None
    }

    fn parse_subagent_usage(
        &self,
        _conversation: Conversation,
    ) -> Option<Asked<ParsedSubagentUsage>> {
        None
    }

    fn transcript_usage(&self, _run: RunTranscript) -> Option<Asked<Option<TranscriptUsage>>> {
        None
    }

    fn transcript_tool_counts(
        &self,
        _run: RunTranscript,
        _window: CallWindow,
    ) -> Option<Asked<Option<TranscriptToolCounts>>> {
        None
    }

    fn transcript_tool_result_tokens(
        &self,
        _run: RunTranscript,
        _window: CallWindow,
    ) -> Option<Asked<Option<indexmap::IndexMap<String, Number>>>> {
        None
    }

    fn transcript_tool_results_written(
        &self,
        _run: RunTranscript,
        _tool_use_id: &str,
    ) -> Option<Asked<Option<bool>>> {
        None
    }

    // Asking it one question.

    /// `summarize`. The run goes on when the answer is dropped, and cleans up behind itself.
    fn summarize(&self, _request: AnswerRequest) -> Option<Asked<String>> {
        None
    }

    /// `answerFromContext`. It goes on as `summarize` does.
    fn answer_from_context(&self, _request: AnswerRequest) -> Option<Asked<String>> {
        None
    }

    /// `openAnswerSession`: a CLI that stays for more questions.
    fn open_answer_session(
        &self,
        _input: AnswerSessionInput,
    ) -> Option<Result<Arc<dyn AnswerSession>, Caught>> {
        None
    }

    // Folders that go away.

    fn on_project_relocated(&self, _old_path: &str, _new_path: &str) -> Option<Asked<()>> {
        None
    }

    fn on_worktree_removed(
        &self,
        _worktree_path: &str,
        _place: Option<&CliPlace>,
    ) -> Option<Asked<()>> {
        None
    }

    /// `sweepRemovedFolderTrust`: how many entries went.
    fn sweep_removed_folder_trust(&self) -> Option<Asked<usize>> {
        None
    }
}
