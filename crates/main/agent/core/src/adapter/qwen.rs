//! Qwen Code.

use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli_target::CliPlace;
use kangentic_agent_launch::conversation::{
    CallWindow, TranscriptPageRead, TranscriptPageReadRequest,
};
use kangentic_agent_qwen_code::spawn::{self, AdapterServices};
use kangentic_agent_qwen_code::{QwenAdapter, session_text};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_shared_content::error_reporting::user_configuration_error::UserSetupMatch;
use kangentic_shared_types::{
    AgentCapabilities, AgentDetectionInfoKangenticMcp, Number, SubmissionContextType,
    TranscriptToolCounts, TranscriptUsage,
};

use super::antigravity::spawn_options;
use super::errors::Failure;
use super::facts::keys;
use super::run::{blocking, may_fail, runs_on, waits};
use super::{
    AgentAdapter, AgentFacts, AnswerRequest, Asked, ConfiguredModel, Conversation,
    ConversationProof, Feature, GoneConversation, ParsedSubagentUsage, ParsedTranscript,
    ParsedTranscriptWindow, PromptDelivery, RunTranscript, SettingsChangeSpec, SpawnCommandOptions,
    SubagentTranscriptSignature, SubmissionVerifier, WindowRequest,
};

pub struct QwenAgent {
    adapter: Arc<QwenAdapter>,
    facts: AgentFacts,
}

impl QwenAgent {
    #[must_use]
    pub fn new(services: AdapterServices) -> Self {
        Self {
            adapter: Arc::new(QwenAdapter::new(services)),
            facts: Self::declared(),
        }
    }

    /// The adapter itself, for what only Qwen has.
    #[must_use]
    pub const fn adapter(&self) -> &Arc<QwenAdapter> {
        &self.adapter
    }

    fn declared() -> AgentFacts {
        AgentFacts {
            name: QwenAdapter::NAME,
            display_name: QwenAdapter::DISPLAY_NAME,
            session_type: QwenAdapter::SESSION_TYPE,
            process_names: QwenAdapter::PROCESS_NAMES,
            resume_prompt_delivery: PromptDelivery::CommandLine,
            fresh_prompt_delivery: None,
            permissions: QwenAdapter::permissions(),
            default_permission: QwenAdapter::DEFAULT_PERMISSION,
            remote_cli_name: Some(QwenAdapter::REMOTE_CLI_NAME),
            remote_files: Some(QwenAdapter::REMOTE_FILES),
            kangentic_mcp: Some(AgentDetectionInfoKangenticMcp::PerSession),
            design_model: None,
            design_effort: None,
            exit_sequence: keys(&QwenAdapter::EXIT_SEQUENCE),
            prompt_end_keys: None,
            hung_turn: None,
            background_commands: Some(QwenAdapter::BACKGROUND_COMMANDS),
            transcript_has_timestamps: true,
            subagent_spawn_tools: &[QwenAdapter::SUBAGENT_SPAWN_TOOL_NAME],
            file_change_tools: QwenAdapter::file_change_tools(),
            can_verify_slash_submission: None,
            can_escalate_on_verification_failure: Some(
                QwenAdapter::CAN_ESCALATE_ON_VERIFICATION_FAILURE,
            ),
            requires_agent_session_id_for_verification: None,
            pasted_image_native_extensions: &[],
            pasted_image_reference_template: None,
            answer_capabilities: Some(QwenAdapter::answer_capabilities()),
            reports_turn_end: QwenAdapter::REPORTS_TURN_END,
            features: &[
                Feature::AnswersFromContext,
                Feature::ConfiguredModel,
                Feature::DiscoversCapabilities,
                Feature::IdentifiesUserSetupFailure,
                Feature::InjectsSettings,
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

impl AgentAdapter for QwenAgent {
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
        may_fail(async move { adapter.ensure_trust(&folder, place.as_ref()).await })
    }

    fn build_command(&self, options: &SpawnCommandOptions) -> Result<String, Caught> {
        let command = self.adapter.build_command(&spawn_options(options));
        command.map_err(|error| error.caught())
    }

    fn remove_hooks(&self, directory: &str, session_id: Option<&str>) {
        self.adapter.remove_hooks(directory, session_id);
    }

    fn detect_first_output(&self, data: &str) -> bool {
        QwenAdapter::detect_first_output(data)
    }

    fn configured_model_from_command(&self, command: &str) -> Option<ConfiguredModel> {
        configured_model!(session_text::configured_model_from_command(command))
    }

    fn identify_user_setup_failure(&self, final_output: &str) -> Option<UserSetupMatch> {
        self.adapter.identify_user_setup_failure(final_output)
    }

    fn submission_verifier(&self, kind: SubmissionContextType) -> Option<SubmissionVerifier> {
        if kind != SubmissionContextType::CommandInjection {
            return None;
        }
        let adapter = self.adapter.clone();
        Some(Arc::new(move |context| {
            let adapter = adapter.clone();
            blocking(move || adapter.was_submitted(&context))
        }))
    }

    fn injection_sequence(&self, change: &SettingsChangeSpec) -> Option<Vec<String>> {
        let change = settings_change!(spawn::SettingsChangeSpec, change);
        Some(session_text::injection_sequence(&change))
    }

    fn locate_session_history_file(&self, conversation: Conversation) -> Asked<Option<String>> {
        let adapter = self.adapter.clone();
        waits(async move {
            let (id, cwd) = (&conversation.agent_session_id, &conversation.cwd);
            adapter
                .locate_session_history_file(id, cwd, conversation.place.as_ref())
                .await
        })
    }

    fn prove_conversation_gone(
        &self,
        conversation: GoneConversation,
    ) -> Option<Asked<ConversationProof>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            let paths: Vec<&str> = conversation
                .reported_paths
                .iter()
                .map(String::as_str)
                .collect();
            let (id, cwd) = (&conversation.agent_session_id, &conversation.cwd);
            adapter
                .is_conversation_gone(id, &paths, cwd, conversation.place.as_ref())
                .into()
        }))
    }

    fn parse_transcript(&self, conversation: Conversation) -> Option<Asked<ParsedTranscript>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            let (id, cwd) = (&conversation.agent_session_id, &conversation.cwd);
            transcript!(adapter.parse_transcript(id, cwd, conversation.place.as_ref()))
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
            let (id, cwd) = (&conversation.agent_session_id, &conversation.cwd);
            adapter.read_transcript_page(id, cwd, &request, conversation.place.as_ref())
        }))
    }

    fn stat_subagent_transcripts(
        &self,
        conversation: &Conversation,
    ) -> Option<SubagentTranscriptSignature> {
        let (id, cwd) = (&conversation.agent_session_id, &conversation.cwd);
        subagent_signature!(self.adapter.stat_subagent_transcripts(
            id,
            cwd,
            conversation.place.as_ref()
        ))
    }

    fn parse_subagent_usage(
        &self,
        conversation: Conversation,
    ) -> Option<Asked<ParsedSubagentUsage>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            let (id, cwd) = (&conversation.agent_session_id, &conversation.cwd);
            subagent_usage!(adapter.parse_subagent_usage(id, cwd, conversation.place.as_ref()))
        }))
    }

    fn transcript_usage(&self, run: RunTranscript) -> Option<Asked<Option<TranscriptUsage>>> {
        let adapter = self.adapter.clone();
        Some(waits(async move {
            adapter.transcript_usage(run.as_input()).await
        }))
    }

    fn transcript_tool_counts(
        &self,
        run: RunTranscript,
        window: CallWindow,
    ) -> Option<Asked<Option<TranscriptToolCounts>>> {
        let adapter = self.adapter.clone();
        Some(waits(async move {
            adapter.transcript_tool_counts(run.as_input(), window).await
        }))
    }

    fn transcript_tool_result_tokens(
        &self,
        run: RunTranscript,
        window: CallWindow,
    ) -> Option<Asked<Option<IndexMap<String, Number>>>> {
        let adapter = self.adapter.clone();
        Some(waits(async move {
            adapter
                .transcript_tool_result_tokens(run.as_input(), window)
                .await
        }))
    }

    fn summarize(&self, request: AnswerRequest) -> Option<Asked<String>> {
        let adapter = self.adapter.clone();
        Some(runs_on(async move {
            let model = request.model.as_deref();
            adapter
                .summarize(&request.prompt, &request.cli_path, &request.cwd, model)
                .await
        }))
    }

    fn answer_from_context(&self, request: AnswerRequest) -> Option<Asked<String>> {
        let adapter = self.adapter.clone();
        Some(runs_on(async move {
            let model = request.model.as_deref();
            adapter
                .answer_from_context(&request.prompt, &request.cli_path, &request.cwd, model)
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
