//! Kilo CLI.

use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_kilo::{
    KiloAdapter, describe_kilo_startup_failure, kilo_names_missing_conversation,
};
use kangentic_agent_launch::conversation::{
    CallWindow, TranscriptPageRead, TranscriptPageReadRequest,
};
use kangentic_agent_launch::launch::CreateSessionRequest;
use kangentic_agent_opencode::spawn::AdapterServices;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_shared_types::{
    AgentCapabilities, AgentExecutionServer, AgentLiveTelemetryUnsupported,
    AgentRemoteExecutionInfo, Number, RemoteServerStatus, ResolvedExecutionTarget,
    SessionIdCreation, TranscriptToolCounts, TranscriptUsage,
};

use super::claude::{exit_steps, spawn_options};
use super::errors::Failure;
use super::opencode::{Question, stored_window, transcript_input};
use super::run::{blocking, ready, runs_on, waits};
use super::{
    AgentAdapter, AgentFacts, AnswerRequest, Asked, CapabilitiesListener, ConfiguredModel,
    Conversation, ConversationProof, Feature, GoneConversation, ParsedSubagentUsage,
    ParsedTranscript, ParsedTranscriptWindow, PromptDelivery, RemoteExecution, RunTranscript,
    SettingsChangeSpec, SpawnCommandOptions, SubagentTranscriptSignature, Variables, WindowRequest,
};

pub struct KiloAgent {
    adapter: Arc<KiloAdapter>,
    facts: AgentFacts,
}

impl KiloAgent {
    #[must_use]
    pub fn new(services: AdapterServices) -> Self {
        Self {
            adapter: Arc::new(KiloAdapter::new(services)),
            facts: Self::declared(),
        }
    }

    /// The adapter itself, for what only Kilo has.
    #[must_use]
    pub const fn adapter(&self) -> &Arc<KiloAdapter> {
        &self.adapter
    }

    fn declared() -> AgentFacts {
        AgentFacts {
            name: KiloAdapter::NAME,
            display_name: KiloAdapter::DISPLAY_NAME,
            session_type: KiloAdapter::SESSION_TYPE,
            process_names: &KiloAdapter::PROCESS_NAMES,
            resume_prompt_delivery: PromptDelivery::Typed,
            fresh_prompt_delivery: None,
            permissions: KiloAdapter::permissions(),
            default_permission: KiloAdapter::DEFAULT_PERMISSION,
            remote_cli_name: None,
            remote_files: None,
            kangentic_mcp: Some(KiloAdapter::KANGENTIC_MCP),
            design_model: None,
            design_effort: None,
            exit_sequence: exit_steps(&KiloAdapter::EXIT_SEQUENCE),
            prompt_end_keys: None,
            hung_turn: None,
            background_commands: None,
            transcript_has_timestamps: true,
            subagent_spawn_tools: &[KiloAdapter::SUBAGENT_SPAWN_TOOL],
            file_change_tools: KiloAdapter::file_change_tools(),
            can_verify_slash_submission: Some(KiloAdapter::CAN_VERIFY_SLASH_SUBMISSION),
            can_escalate_on_verification_failure: None,
            requires_agent_session_id_for_verification: None,
            pasted_image_native_extensions: &KiloAdapter::PASTED_IMAGE_NATIVE_EXTENSIONS,
            pasted_image_reference_template: None,
            answer_capabilities: Some(KiloAdapter::ANSWER_CAPABILITIES),
            reports_turn_end: KiloAdapter::REPORTS_TURN_END,
            features: &[
                Feature::AbandonsFreshSession,
                Feature::AnswersFromContext,
                Feature::BuildsEnv,
                Feature::CapturesInteractiveSessionId,
                Feature::ConfiguredModel,
                Feature::CreatesSessionId,
                Feature::DescribesStartupFailure,
                Feature::DiscoversCapabilities,
                Feature::InjectsSettings,
                Feature::ModelDisplayName,
                Feature::NamesMissingConversation,
                Feature::ParsesSubagentUsage,
                Feature::ParsesTranscript,
                Feature::ParsesTranscriptWindow,
                Feature::ProbesAuth,
                Feature::ProvesConversationGone,
                Feature::ProvesConversationGoneWithoutReportedPath,
                Feature::ReadsTranscriptPage,
                Feature::RemoteExecution,
                Feature::ReportsCapabilityChanges,
                Feature::ReportsCompaction,
                Feature::RestoresPermissionModeOnResume,
                Feature::ScopesTranscriptReadsByTime,
                Feature::StatedPermissionModeWinsOnResume,
                Feature::StatsSubagentTranscripts,
                Feature::Summarizes,
                Feature::SupportsReadOnlyLaunch,
                Feature::TakesProjectRelocation,
                Feature::TranscriptToolCounts,
                Feature::TranscriptToolResultTokens,
                Feature::TranscriptUsage,
            ],
        }
    }
}

impl RemoteExecution for KiloAgent {
    fn info(&self) -> AgentRemoteExecutionInfo {
        KiloAdapter::remote_execution_info()
    }

    fn probe_server(&self, server: AgentExecutionServer) -> Asked<RemoteServerStatus> {
        let adapter = self.adapter.clone();
        waits(async move { adapter.probe_server(&server).await })
    }

    fn known_targets(&self) -> Vec<(String, ResolvedExecutionTarget)> {
        self.adapter.known_targets()
    }

    fn adopt_targets(&self, targets: Vec<(String, ResolvedExecutionTarget)>) {
        self.adapter.adopt_targets(targets);
    }
}

impl AgentAdapter for KiloAgent {
    detected_by!(invalidate_detection_cache());

    fn live_telemetry_unsupported(&self) -> Option<AgentLiveTelemetryUnsupported> {
        Some(KiloAdapter::live_telemetry_unsupported())
    }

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

    fn on_capabilities_changed(&self, listener: CapabilitiesListener) {
        self.adapter.on_capabilities_changed(listener);
    }

    fn probe_auth(&self, _cli_path: &str) -> Option<Asked<Option<bool>>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || adapter.probe_auth()))
    }

    fn remote_execution(&self) -> Option<&dyn RemoteExecution> {
        Some(self)
    }

    fn ensure_trust(&self, _working_directory: &str, _place: Option<&CliPlace>) -> Asked<()> {
        ready(())
    }

    fn create_session_id(&self, request: CreateSessionRequest) -> Option<Asked<SessionIdCreation>> {
        let adapter = self.adapter.clone();
        Some(waits(async move {
            let (server, launch) = request.server.unzip();
            adapter
                .create_session_id(&request.working_directory, server.as_ref(), launch.as_ref())
                .await
        }))
    }

    fn abandon_fresh_session(&self, session_id: &str, execution_target: &ResolvedExecutionTarget) {
        self.adapter
            .abandon_fresh_session(session_id, execution_target);
    }

    fn build_command(&self, options: &SpawnCommandOptions) -> Result<String, Caught> {
        let command = self.adapter.build_command(&spawn_options(options));
        command.map_err(|error| error.caught())
    }

    fn build_env(&self, options: &SpawnCommandOptions) -> Result<Option<Variables>, Caught> {
        Ok(self.adapter.build_env(&spawn_options(options)))
    }

    fn detect_first_output(&self, data: &str) -> bool {
        KiloAdapter::detect_first_output(data)
    }

    fn configured_model_from_command(&self, command: &str) -> Option<ConfiguredModel> {
        configured_model!(self.adapter.configured_model_from_command(command))
    }

    fn model_display_name(&self, model_id: &str) -> Option<String> {
        self.adapter.model_display_name(model_id)
    }

    fn describe_startup_failure(&self, final_output: &str) -> Option<String> {
        describe_kilo_startup_failure(final_output)
    }

    fn names_missing_conversation(&self, final_output: &str, agent_session_id: &str) -> bool {
        kilo_names_missing_conversation(final_output, agent_session_id)
    }

    /// Kilo's commands open a picker, so nothing is typed.
    fn injection_sequence(&self, _change: &SettingsChangeSpec) -> Option<Vec<String>> {
        Some(Vec::new())
    }

    fn locate_session_history_file(&self, conversation: Conversation) -> Asked<Option<String>> {
        let adapter = self.adapter.clone();
        blocking(move || {
            adapter.locate_session_history_file(&conversation.agent_session_id, &conversation.cwd)
        })
    }

    fn prove_conversation_gone(
        &self,
        conversation: GoneConversation,
    ) -> Option<Asked<ConversationProof>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            let (id, cwd) = (&conversation.agent_session_id, &conversation.cwd);
            adapter
                .prove_conversation_gone(id, cwd, conversation.place.as_ref())
                .into()
        }))
    }

    fn parse_transcript(&self, conversation: Conversation) -> Option<Asked<ParsedTranscript>> {
        let adapter = self.adapter.clone();
        Some(waits(async move {
            let (id, cwd) = (&conversation.agent_session_id, &conversation.cwd);
            let parsed = adapter.parse_transcript(id, cwd).await;
            ParsedTranscript {
                entries: Arc::new(parsed.entries),
                source_path: parsed.source_path,
                total_position: parsed.total_position,
            }
        }))
    }

    fn parse_transcript_window(
        &self,
        conversation: Conversation,
        window: WindowRequest,
    ) -> Option<Asked<ParsedTranscriptWindow>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            let (id, cwd) = (&conversation.agent_session_id, &conversation.cwd);
            let parsed =
                adapter.parse_transcript_window(id, cwd, window.start_byte, window.max_bytes);
            stored_window(parsed, window)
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
            )
        }))
    }

    fn stat_subagent_transcripts(
        &self,
        conversation: &Conversation,
    ) -> Option<SubagentTranscriptSignature> {
        let (id, cwd) = (&conversation.agent_session_id, &conversation.cwd);
        subagent_signature!(self.adapter.subagent_signature(id, cwd))
    }

    fn parse_subagent_usage(
        &self,
        conversation: Conversation,
    ) -> Option<Asked<ParsedSubagentUsage>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            subagent_usage!(
                adapter.subagent_usage(&conversation.agent_session_id, &conversation.cwd)
            )
        }))
    }

    fn transcript_usage(&self, run: RunTranscript) -> Option<Asked<Option<TranscriptUsage>>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            adapter.transcript_usage(&transcript_input(&run, CallWindow::default()))
        }))
    }

    fn transcript_tool_counts(
        &self,
        run: RunTranscript,
        window: CallWindow,
    ) -> Option<Asked<Option<TranscriptToolCounts>>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            adapter.transcript_tool_counts(&transcript_input(&run, window))
        }))
    }

    fn transcript_tool_result_tokens(
        &self,
        run: RunTranscript,
        window: CallWindow,
    ) -> Option<Asked<Option<IndexMap<String, Number>>>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            adapter.transcript_tool_result_tokens(&transcript_input(&run, window))
        }))
    }

    fn summarize(&self, request: AnswerRequest) -> Option<Asked<String>> {
        let adapter = self.adapter.clone();
        Some(runs_on(async move {
            let (model, run_directory) =
                (request.model.as_deref(), request.run_directory.as_deref());
            adapter
                .summarize(
                    &request.prompt,
                    &request.cli_path,
                    &request.cwd,
                    model,
                    run_directory,
                )
                .await
        }))
    }

    fn answer_from_context(&self, request: AnswerRequest) -> Option<Asked<String>> {
        let (adapter, question) = (self.adapter.clone(), Question::from(request));
        Some(runs_on(async move {
            let options = question.options.as_options(question.on_event);
            let model = question.model.as_deref();
            adapter
                .answer_from_context(
                    question.prompt,
                    &question.cli_path,
                    &question.cwd,
                    model,
                    options,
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
}
