//! Gemini CLI.

use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli_target::CliPlace;
use kangentic_agent_gemini as shared;
use kangentic_agent_gemini::AgentServices;
use kangentic_agent_gemini::gemini::GeminiAdapter;
use kangentic_agent_launch::conversation::{
    CallWindow, TranscriptPageRead, TranscriptPageReadRequest,
};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_shared_content::error_reporting::user_configuration_error::UserSetupMatch;
use kangentic_shared_types::{
    AgentCapabilities, AgentDetectionInfoKangenticMcp, Number, TranscriptToolCounts,
    TranscriptUsage,
};

use super::convert::usage_model;
use super::copilot::{Question, settings_change, transcript_source};
use super::errors::Failure;
use super::facts::keys;
use super::run::{blocking, runs_on, waits};
use super::{
    AgentAdapter, AgentFacts, AnswerRequest, Asked, ConfiguredModel, Conversation,
    ConversationProof, Feature, GoneConversation, ParsedSubagentUsage, ParsedTranscript,
    ParsedTranscriptWindow, PromptDelivery, RunTranscript, SettingsChangeSpec, SpawnCommandOptions,
    SubagentTranscriptSignature, Variables, WindowRequest,
};

pub struct GeminiAgent {
    adapter: Arc<GeminiAdapter>,
    facts: AgentFacts,
}

impl GeminiAgent {
    #[must_use]
    pub fn new(services: AgentServices) -> Self {
        Self {
            adapter: Arc::new(GeminiAdapter::new(services)),
            facts: Self::declared(),
        }
    }

    /// The adapter itself, for what only Gemini has.
    #[must_use]
    pub const fn adapter(&self) -> &Arc<GeminiAdapter> {
        &self.adapter
    }

    fn declared() -> AgentFacts {
        AgentFacts {
            name: GeminiAdapter::NAME,
            display_name: GeminiAdapter::DISPLAY_NAME,
            session_type: GeminiAdapter::SESSION_TYPE,
            process_names: GeminiAdapter::PROCESS_NAMES,
            resume_prompt_delivery: PromptDelivery::CommandLine,
            fresh_prompt_delivery: None,
            permissions: GeminiAdapter::permissions(),
            default_permission: GeminiAdapter::DEFAULT_PERMISSION,
            remote_cli_name: Some(GeminiAdapter::REMOTE_CLI_NAME),
            remote_files: Some(GeminiAdapter::REMOTE_FILES),
            kangentic_mcp: Some(AgentDetectionInfoKangenticMcp::PerSession),
            design_model: None,
            design_effort: None,
            exit_sequence: keys(GeminiAdapter::EXIT_SEQUENCE),
            prompt_end_keys: None,
            hung_turn: None,
            background_commands: Some(GeminiAdapter::BACKGROUND_COMMANDS),
            transcript_has_timestamps: true,
            subagent_spawn_tools: &[],
            file_change_tools: GeminiAdapter::file_change_tools(),
            can_verify_slash_submission: None,
            can_escalate_on_verification_failure: None,
            requires_agent_session_id_for_verification: None,
            pasted_image_native_extensions: GeminiAdapter::PASTED_IMAGE_NATIVE_EXTENSIONS,
            pasted_image_reference_template: None,
            answer_capabilities: Some(GeminiAdapter::answer_capabilities()),
            reports_turn_end: GeminiAdapter::REPORTS_TURN_END,
            features: &[
                Feature::AnswersFromContext,
                Feature::BuildsEnv,
                Feature::ConfiguredModel,
                Feature::DiscoversCapabilities,
                Feature::IdentifiesUserSetupFailure,
                Feature::InjectsSettings,
                Feature::ModelDisplayName,
                Feature::ParsesSubagentUsage,
                Feature::ParsesTranscript,
                Feature::ParsesTranscriptWindow,
                Feature::ProvesConversationGone,
                Feature::ReadsTranscriptPage,
                Feature::ReportsCompaction,
                Feature::ScopesTranscriptReadsByTime,
                Feature::StatsSubagentTranscripts,
                Feature::Summarizes,
                Feature::SupportsCallerSessionId,
                Feature::SupportsReadableDirectories,
                Feature::SupportsWslCli,
                Feature::TakesProjectRelocation,
                Feature::TakesWorktreeRemoval,
                Feature::TranscriptToolCounts,
                Feature::TranscriptToolResultTokens,
                Feature::TranscriptUsage,
            ],
        }
    }
}

/// The options as the adapters of Gemini and Grok have them.
pub(super) fn spawn_options(options: &SpawnCommandOptions) -> shared::SpawnCommandOptions {
    let permission_mode = options.known_permission_mode();
    let has_account_folder = options.folder_account().is_some();
    let options = options.clone();
    shared::SpawnCommandOptions {
        agent_path: options.agent_path,
        prompt: options.prompt,
        cwd: options.cwd,
        permission_mode,
        session_id: options.session_id,
        resume: options.resume,
        non_interactive: options.non_interactive,
        status_output_path: options.status_output_path,
        events_output_path: options.events_output_path,
        capture_prompt_text: options.capture_prompt_text,
        shell: options.shell,
        mcp_server_enabled: options.mcp_server_enabled,
        mcp_server_url: options.mcp_server_url,
        mcp_server_token: options.mcp_server_token,
        model: options.model,
        effort: options.effort,
        pty_session_id: options.pty_session_id,
        cli_target: options.cli_target,
        project_root: options.project_root,
        readable_directories: options.readable_directories,
        has_account_folder,
    }
}

impl AgentAdapter for GeminiAgent {
    detected_by!(invalidate_detection_cache());

    fn discover_capabilities(
        &self,
        cli_path: &str,
        _force_refresh: bool,
    ) -> Asked<AgentCapabilities> {
        let (adapter, cli_path) = (self.adapter.clone(), cli_path.to_owned());
        waits(async move { adapter.discover_capabilities(&cli_path).await })
    }

    fn ensure_trust(&self, working_directory: &str, place: Option<&CliPlace>) -> Asked<()> {
        let adapter = self.adapter.clone();
        let (folder, place) = (working_directory.to_owned(), place.cloned());
        waits(async move { adapter.ensure_trust(&folder, place.as_ref()).await })
    }

    fn build_command(&self, options: &SpawnCommandOptions) -> Result<String, Caught> {
        let command = self.adapter.build_command(&spawn_options(options));
        command.map_err(|error| error.caught())
    }

    fn build_env(&self, options: &SpawnCommandOptions) -> Result<Option<Variables>, Caught> {
        Ok(self.adapter.build_env(&spawn_options(options)))
    }

    fn remove_hooks(&self, directory: &str, session_id: Option<&str>) {
        self.adapter.remove_hooks(directory, session_id);
    }

    fn detect_first_output(&self, data: &str) -> bool {
        GeminiAdapter::detect_first_output(data)
    }

    fn configured_model_from_command(&self, command: &str) -> Option<ConfiguredModel> {
        GeminiAdapter::configured_model_from_command(command).map(usage_model)
    }

    fn model_display_name(&self, model_id: &str) -> Option<String> {
        GeminiAdapter::model_display_name(model_id)
    }

    fn identify_user_setup_failure(&self, final_output: &str) -> Option<UserSetupMatch> {
        self.adapter.identify_user_setup_failure(final_output)
    }

    fn injection_sequence(&self, change: &SettingsChangeSpec) -> Option<Vec<String>> {
        Some(GeminiAdapter::injection_sequence(settings_change(change)))
    }

    fn locate_session_history_file(&self, conversation: Conversation) -> Asked<Option<String>> {
        let adapter = self.adapter.clone();
        waits(async move {
            adapter
                .locate_session_history_file(
                    &conversation.agent_session_id,
                    &conversation.cwd,
                    conversation.place.as_ref(),
                    conversation.reported_path.as_deref(),
                )
                .await
        })
    }

    fn prove_conversation_gone(
        &self,
        conversation: GoneConversation,
    ) -> Option<Asked<ConversationProof>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            adapter
                .prove_conversation_gone(
                    &conversation.agent_session_id,
                    &conversation.reported_paths,
                    &conversation.cwd,
                    conversation.place.as_ref(),
                )
                .into()
        }))
    }

    fn parse_transcript(&self, conversation: Conversation) -> Option<Asked<ParsedTranscript>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            transcript!(adapter.parse_transcript(
                &conversation.agent_session_id,
                &conversation.cwd,
                conversation.place.as_ref(),
                conversation.reported_path.as_deref(),
            ))
        }))
    }

    fn parse_transcript_window(
        &self,
        conversation: Conversation,
        window: WindowRequest,
    ) -> Option<Asked<ParsedTranscriptWindow>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            let parsed = adapter.parse_transcript_window(
                &conversation.agent_session_id,
                &conversation.cwd,
                window.start_byte,
                window.max_bytes,
                conversation.place.as_ref(),
                conversation.reported_path.as_deref(),
            );
            transcript_window!(parsed, window)
        }))
    }

    fn read_transcript_page(
        &self,
        conversation: Conversation,
        request: TranscriptPageReadRequest,
    ) -> Option<Asked<TranscriptPageRead>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            adapter.read_transcript_page(
                &conversation.agent_session_id,
                &conversation.cwd,
                &request,
                conversation.place.as_ref(),
                conversation.reported_path.as_deref(),
            )
        }))
    }

    fn stat_subagent_transcripts(
        &self,
        conversation: &Conversation,
    ) -> Option<SubagentTranscriptSignature> {
        subagent_signature!(self.adapter.stat_subagent_transcripts(
            &conversation.agent_session_id,
            &conversation.cwd,
            conversation.place.as_ref(),
            conversation.reported_path.as_deref(),
        ))
    }

    fn parse_subagent_usage(
        &self,
        conversation: Conversation,
    ) -> Option<Asked<ParsedSubagentUsage>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            subagent_usage!(adapter.parse_subagent_usage(
                &conversation.agent_session_id,
                &conversation.cwd,
                conversation.place.as_ref(),
                conversation.reported_path.as_deref(),
            ))
        }))
    }

    fn transcript_usage(&self, run: RunTranscript) -> Option<Asked<Option<TranscriptUsage>>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            adapter.transcript_usage(transcript_source(&run))
        }))
    }

    fn transcript_tool_counts(
        &self,
        run: RunTranscript,
        window: CallWindow,
    ) -> Option<Asked<Option<TranscriptToolCounts>>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            adapter.transcript_tool_counts(transcript_source(&run), window)
        }))
    }

    fn transcript_tool_result_tokens(
        &self,
        run: RunTranscript,
        window: CallWindow,
    ) -> Option<Asked<Option<IndexMap<String, Number>>>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            adapter.transcript_tool_result_tokens(transcript_source(&run), window)
        }))
    }

    fn summarize(&self, request: AnswerRequest) -> Option<Asked<String>> {
        let (adapter, question) = (self.adapter.clone(), Question::from(request));
        Some(runs_on(async move {
            adapter
                .summarize(
                    &question.prompt,
                    &question.cli_path,
                    &question.cwd,
                    question.options,
                )
                .await
        }))
    }

    fn answer_from_context(&self, request: AnswerRequest) -> Option<Asked<String>> {
        let (adapter, question) = (self.adapter.clone(), Question::from(request));
        Some(runs_on(async move {
            adapter
                .answer_from_context(
                    &question.prompt,
                    &question.cli_path,
                    &question.cwd,
                    question.options,
                )
                .await
        }))
    }

    fn on_project_relocated(&self, old_path: &str, new_path: &str) -> Option<Asked<()>> {
        let adapter = self.adapter.clone();
        let (old_path, new_path) = (old_path.to_owned(), new_path.to_owned());
        Some(blocking(move || {
            adapter.on_project_relocated(&old_path, &new_path)
        }))
    }

    fn on_worktree_removed(
        &self,
        worktree_path: &str,
        place: Option<&CliPlace>,
    ) -> Option<Asked<()>> {
        let adapter = self.adapter.clone();
        let (path, place) = (worktree_path.to_owned(), place.cloned());
        Some(blocking(move || {
            adapter.on_worktree_removed(&path, place.as_ref())
        }))
    }
}
