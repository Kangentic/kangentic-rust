//! Grok Build.

use std::sync::Arc;

use kangentic_agent_common::agent::cli_target::CliPlace;
use kangentic_agent_grok::AgentServices;
use kangentic_agent_grok::GrokAdapter;
use kangentic_agent_launch::conversation::{
    CallWindow, TranscriptPageRead, TranscriptPageReadRequest,
};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_shared_content::error_reporting::user_configuration_error::UserSetupMatch;
use kangentic_shared_types::{
    AgentCapabilities, AgentDetectionInfoKangenticMcp, SessionUsagePatch, SubmissionContextType,
    TranscriptToolCounts, TranscriptUsage,
};

use super::convert::usage_model;
use super::copilot::{Question, settings_change, transcript_source};
use super::errors::Failure;
use super::facts::keys;
use super::gemini::spawn_options;
use super::run::{blocking, runs_on, waits};
use super::{
    AgentAdapter, AgentFacts, AnswerRequest, Asked, ConfiguredModel, Conversation, Feature,
    ParsedTranscript, ParsedTranscriptWindow, PromptDelivery, RunTranscript, SettingsChangeSpec,
    SpawnCommandOptions, SubmissionVerifier, Variables, WindowRequest,
};

pub struct GrokAgent {
    adapter: Arc<GrokAdapter>,
    facts: AgentFacts,
}

impl GrokAgent {
    #[must_use]
    pub fn new(services: AgentServices) -> Self {
        Self {
            adapter: Arc::new(GrokAdapter::new(services)),
            facts: Self::declared(),
        }
    }

    /// The adapter itself, for what only Grok has.
    #[must_use]
    pub const fn adapter(&self) -> &Arc<GrokAdapter> {
        &self.adapter
    }

    fn declared() -> AgentFacts {
        AgentFacts {
            name: GrokAdapter::NAME,
            display_name: GrokAdapter::DISPLAY_NAME,
            session_type: GrokAdapter::SESSION_TYPE,
            process_names: GrokAdapter::PROCESS_NAMES,
            resume_prompt_delivery: PromptDelivery::Typed,
            fresh_prompt_delivery: None,
            permissions: GrokAdapter::permissions(),
            default_permission: GrokAdapter::DEFAULT_PERMISSION,
            remote_cli_name: Some(GrokAdapter::REMOTE_CLI_NAME),
            remote_files: Some(GrokAdapter::REMOTE_FILES),
            kangentic_mcp: Some(AgentDetectionInfoKangenticMcp::PerSession),
            design_model: None,
            design_effort: None,
            exit_sequence: keys(GrokAdapter::EXIT_SEQUENCE),
            prompt_end_keys: None,
            hung_turn: None,
            background_commands: Some(GrokAdapter::BACKGROUND_COMMANDS),
            transcript_has_timestamps: GrokAdapter::TRANSCRIPT_HAS_TIMESTAMPS,
            subagent_spawn_tools: &[GrokAdapter::SUBAGENT_SPAWN_TOOL_NAME],
            file_change_tools: Vec::new(),
            can_verify_slash_submission: Some(GrokAdapter::CAN_VERIFY_SLASH_SUBMISSION),
            can_escalate_on_verification_failure: Some(
                GrokAdapter::CAN_ESCALATE_ON_VERIFICATION_FAILURE,
            ),
            requires_agent_session_id_for_verification: None,
            pasted_image_native_extensions: &[],
            pasted_image_reference_template: None,
            answer_capabilities: Some(GrokAdapter::answer_capabilities()),
            reports_turn_end: GrokAdapter::REPORTS_TURN_END,
            features: &[
                Feature::AnswersFromContext,
                Feature::BuildsEnv,
                Feature::ConfiguredModel,
                Feature::DiscoversCapabilities,
                Feature::IdentifiesUserSetupFailure,
                Feature::InjectsSettings,
                Feature::KangenticMcpBlockedReason,
                Feature::ModelDisplayName,
                Feature::ParsesTranscript,
                Feature::ParsesTranscriptWindow,
                Feature::ProbesAuth,
                Feature::ReadsTranscriptPage,
                Feature::ReportsCompaction,
                Feature::Summarizes,
                Feature::SupportsCallerSessionId,
                Feature::SupportsWslCli,
                Feature::TakesProjectRelocation,
                Feature::TakesWorktreeRemoval,
                Feature::TranscriptToolCounts,
                Feature::TranscriptUsage,
                Feature::UsageFromOutput,
            ],
        }
    }
}

impl AgentAdapter for GrokAgent {
    detected_by!(invalidate_detection_cache());

    fn discover_capabilities(
        &self,
        cli_path: &str,
        force_refresh: bool,
    ) -> Asked<AgentCapabilities> {
        let (adapter, cli_path) = (self.adapter.clone(), cli_path.to_owned());
        waits(async move {
            adapter
                .discover_capabilities(&cli_path, force_refresh)
                .await
        })
    }

    fn probe_auth(&self, cli_path: &str) -> Option<Asked<Option<bool>>> {
        let (adapter, cli_path) = (self.adapter.clone(), cli_path.to_owned());
        Some(waits(async move { adapter.probe_auth(&cli_path).await }))
    }

    fn ensure_trust(&self, working_directory: &str, place: Option<&CliPlace>) -> Asked<()> {
        let adapter = self.adapter.clone();
        let (folder, place) = (working_directory.to_owned(), place.cloned());
        waits(async move { adapter.ensure_trust(&folder, place.as_ref()).await })
    }

    fn kangentic_mcp_blocked_reason(
        &self,
        working_directory: &str,
        place: Option<&CliPlace>,
    ) -> Option<String> {
        self.adapter
            .kangentic_mcp_blocked_reason(working_directory, place)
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
        GrokAdapter::detect_first_output(data)
    }

    fn configured_model_from_command(&self, command: &str) -> Option<ConfiguredModel> {
        self.adapter
            .configured_model_from_command(command)
            .map(usage_model)
    }

    fn model_display_name(&self, model_id: &str) -> Option<String> {
        self.adapter.model_display_name(model_id)
    }

    fn identify_user_setup_failure(&self, final_output: &str) -> Option<UserSetupMatch> {
        GrokAdapter::identify_user_setup_failure(final_output)
    }

    fn usage_from_output(&self, data: &str) -> Option<SessionUsagePatch> {
        self.adapter.usage_from_output(data)
    }

    fn submission_verifier(&self, kind: SubmissionContextType) -> Option<SubmissionVerifier> {
        if kind != SubmissionContextType::CommandInjection {
            return None;
        }
        let adapter = self.adapter.clone();
        Some(Arc::new(move |context| {
            let adapter = adapter.clone();
            blocking(move || adapter.is_command_submitted(&context))
        }))
    }

    fn injection_sequence(&self, change: &SettingsChangeSpec) -> Option<Vec<String>> {
        Some(GrokAdapter::injection_sequence(settings_change(change)))
    }

    fn locate_session_history_file(&self, conversation: Conversation) -> Asked<Option<String>> {
        let adapter = self.adapter.clone();
        blocking(move || {
            adapter.locate_session_history_file(
                &conversation.agent_session_id,
                &conversation.cwd,
                conversation.place.as_ref(),
            )
        })
    }

    fn parse_transcript(&self, conversation: Conversation) -> Option<Asked<ParsedTranscript>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            transcript!(adapter.parse_transcript(
                &conversation.agent_session_id,
                &conversation.cwd,
                conversation.place.as_ref(),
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
            )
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
        _window: CallWindow,
    ) -> Option<Asked<Option<TranscriptToolCounts>>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            adapter.transcript_tool_counts(transcript_source(&run))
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
