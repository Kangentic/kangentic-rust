//! Kimi Code.

use std::sync::Arc;

use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_kimi::AgentServices;
use kangentic_agent_kimi::KimiAdapter;
use kangentic_agent_launch::conversation::{
    CallWindow, TranscriptPageRead, TranscriptPageReadRequest,
};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_shared_types::{
    AgentCapabilities, AgentDetectionInfoKangenticMcp, Number, TranscriptToolCounts,
    TranscriptUsage,
};

use super::convert::usage_model;
use super::copilot::{spawn_options, transcript_source};
use super::errors::Failure;
use super::run::{blocking, ready, runs_on, waits};
use super::{
    AgentAdapter, AgentFacts, AnswerRequest, Asked, ConfiguredModel, Conversation,
    ConversationProof, Feature, GoneConversation, ParsedSubagentUsage, ParsedTranscript,
    ParsedTranscriptWindow, PromptDelivery, RunTranscript, SettingsChangeSpec, SpawnCommandOptions,
    SubagentTranscriptSignature, Variables, WindowRequest,
};

pub struct KimiAgent {
    adapter: Arc<KimiAdapter>,
    facts: AgentFacts,
}

impl KimiAgent {
    #[must_use]
    pub fn new(services: AgentServices) -> Self {
        Self {
            adapter: Arc::new(KimiAdapter::new(services)),
            facts: Self::declared(),
        }
    }

    /// The adapter itself, for what only Kimi has.
    #[must_use]
    pub const fn adapter(&self) -> &Arc<KimiAdapter> {
        &self.adapter
    }

    /// In the original its tools are `shared-folder`, and it reports no background commands, on a computer
    /// without Node.js. The program that brings them here needs none.
    fn declared() -> AgentFacts {
        AgentFacts {
            name: KimiAdapter::NAME,
            display_name: KimiAdapter::DISPLAY_NAME,
            session_type: KimiAdapter::SESSION_TYPE,
            process_names: KimiAdapter::PROCESS_NAMES,
            resume_prompt_delivery: PromptDelivery::Typed,
            fresh_prompt_delivery: Some(PromptDelivery::Typed),
            permissions: KimiAdapter::permissions(),
            default_permission: KimiAdapter::DEFAULT_PERMISSION,
            remote_cli_name: Some(KimiAdapter::REMOTE_CLI_NAME),
            remote_files: Some(KimiAdapter::REMOTE_FILES),
            kangentic_mcp: Some(AgentDetectionInfoKangenticMcp::PerSession),
            design_model: None,
            design_effort: None,
            exit_sequence: KimiAdapter::exit_sequence(),
            prompt_end_keys: None,
            hung_turn: None,
            background_commands: Some(KimiAdapter::BACKGROUND_COMMANDS),
            transcript_has_timestamps: true,
            subagent_spawn_tools: &[KimiAdapter::SUBAGENT_SPAWN_TOOL_NAME],
            file_change_tools: KimiAdapter::file_change_tools(),
            can_verify_slash_submission: None,
            can_escalate_on_verification_failure: None,
            requires_agent_session_id_for_verification: None,
            pasted_image_native_extensions: &[],
            pasted_image_reference_template: None,
            answer_capabilities: None,
            reports_turn_end: KimiAdapter::REPORTS_TURN_END,
            features: &[
                Feature::BuildsEnv,
                Feature::CapturesInteractiveSessionId,
                Feature::ConfiguredModel,
                Feature::DiscoversCapabilities,
                Feature::InjectsSettings,
                Feature::KangenticMcpBlockedReason,
                Feature::ModelDisplayName,
                Feature::ParsesSubagentUsage,
                Feature::ParsesTranscript,
                Feature::ParsesTranscriptWindow,
                Feature::ProbesAuth,
                Feature::ProvesConversationGone,
                Feature::ReadsTranscriptPage,
                Feature::ReportsCompaction,
                Feature::ScopesTranscriptReadsByTime,
                Feature::StatsSubagentTranscripts,
                Feature::Summarizes,
                Feature::SupportsWslCli,
                Feature::TranscriptToolCounts,
                Feature::TranscriptUsage,
            ],
        }
    }
}

impl AgentAdapter for KimiAgent {
    detected_by!(invalidate_detection_cache());

    fn discover_capabilities(
        &self,
        cli_path: &str,
        _force_refresh: bool,
    ) -> Asked<AgentCapabilities> {
        let (adapter, cli_path) = (self.adapter.clone(), cli_path.to_owned());
        waits(async move { adapter.discover_capabilities(&cli_path).await })
    }

    fn probe_auth(&self, cli_path: &str) -> Option<Asked<Option<bool>>> {
        let (adapter, cli_path) = (self.adapter.clone(), cli_path.to_owned());
        Some(waits(async move { adapter.probe_auth(&cli_path).await }))
    }

    fn ensure_trust(&self, _working_directory: &str, _place: Option<&CliPlace>) -> Asked<()> {
        ready(())
    }

    fn kangentic_mcp_blocked_reason(
        &self,
        working_directory: &str,
        _place: Option<&CliPlace>,
    ) -> Option<String> {
        self.adapter.kangentic_mcp_blocked_reason(working_directory)
    }

    fn build_command(&self, options: &SpawnCommandOptions) -> Result<String, Caught> {
        options.refuse_unknown_mode("kimiPermissionFlags")?;
        let command = self.adapter.build_command(&spawn_options(options));
        command.map_err(|error| error.caught())
    }

    fn build_env(&self, options: &SpawnCommandOptions) -> Result<Option<Variables>, Caught> {
        Ok(Some(self.adapter.build_env(&spawn_options(options))))
    }

    fn remove_hooks(&self, directory: &str, session_id: Option<&str>) {
        self.adapter.remove_hooks(directory, session_id);
    }

    fn detect_first_output(&self, data: &str) -> bool {
        KimiAdapter::detect_first_output(data)
    }

    fn configured_model_from_command(&self, command: &str) -> Option<ConfiguredModel> {
        self.adapter
            .configured_model_from_command(command)
            .map(usage_model)
    }

    fn model_display_name(&self, model_id: &str) -> Option<String> {
        self.adapter.model_display_name(model_id)
    }

    /// Kimi's `/model` opens a picker, and it has no command for the effort, so nothing is typed.
    fn injection_sequence(&self, _change: &SettingsChangeSpec) -> Option<Vec<String>> {
        Some(Vec::new())
    }

    fn locate_session_history_file(&self, conversation: Conversation) -> Asked<Option<String>> {
        let adapter = self.adapter.clone();
        blocking(move || {
            adapter.locate_session_history_file(
                &conversation.agent_session_id,
                conversation.place.as_ref(),
            )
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
                    conversation.place.as_ref(),
                )
                .into()
        }))
    }

    fn parse_transcript(&self, conversation: Conversation) -> Option<Asked<ParsedTranscript>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            transcript!(
                adapter
                    .parse_transcript(&conversation.agent_session_id, conversation.place.as_ref())
            )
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
                &request,
                conversation.place.as_ref(),
            )
        }))
    }

    fn stat_subagent_transcripts(
        &self,
        conversation: &Conversation,
    ) -> Option<SubagentTranscriptSignature> {
        let place = conversation.place.as_ref();
        subagent_signature!(
            self.adapter
                .stat_subagent_transcripts(&conversation.agent_session_id, place)
        )
    }

    fn parse_subagent_usage(
        &self,
        conversation: Conversation,
    ) -> Option<Asked<ParsedSubagentUsage>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            subagent_usage!(
                adapter.parse_subagent_usage(
                    &conversation.agent_session_id,
                    conversation.place.as_ref()
                )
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
        window: CallWindow,
    ) -> Option<Asked<Option<TranscriptToolCounts>>> {
        let adapter = self.adapter.clone();
        // A whole time is before a bound with a fraction exactly when it is before the next whole number.
        let whole = |time_ms: f64| Number::new(time_ms.ceil()).as_i64();
        let since_ms = window.since_ms.and_then(whole);
        let until_ms = window.until_ms.and_then(whole);
        Some(blocking(move || {
            adapter.transcript_tool_counts(transcript_source(&run), since_ms, until_ms)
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
}
