//! OpenCode.

use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli_target::CliPlace;
use kangentic_agent_launch::answer::AnswerStreamEvent;
use kangentic_agent_launch::conversation::{
    CallWindow, TranscriptPageRead, TranscriptPageReadRequest,
};
use kangentic_agent_launch::launch::CreateSessionRequest;
use kangentic_agent_opencode::opencode::{
    OpenCodeAdapter, OpenCodeParsedWindow, OpenCodeTranscriptInput,
    describe_open_code_startup_failure, identify_open_code_user_setup_failure,
};
use kangentic_agent_opencode::spawn::{
    AdapterServices, AnswerOptions, AnswerRetrieval, SpawnOptions,
};
use kangentic_agent_opencode::store::TimeWindow;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_shared_content::error_reporting::user_configuration_error::UserSetupMatch;
use kangentic_shared_types::{
    AgentCapabilities, AgentDetectionInfoKangenticMcp, AgentExecutionServer,
    AgentLiveTelemetryUnsupported, AgentRemoteExecutionInfo, Number, RemoteServerStatus,
    ResolvedExecutionTarget, SessionIdCreation, SpawnPluginMajor, SubmissionContextType,
    TranscriptToolCounts, TranscriptUsage,
};

use super::convert::event_listener;
use super::errors::Failure;
use super::facts::keys;
use super::run::{blocking, runs_on, waits};
use super::{
    AgentAdapter, AgentFacts, AnswerRequest, Asked, CapabilitiesListener, ConfiguredModel,
    Conversation, Feature, ParsedSubagentUsage, ParsedTranscript, ParsedTranscriptWindow,
    PromptDelivery, RemoteExecution, Retrieval, RunTranscript, SettingsChangeSpec,
    SpawnCommandOptions, SubagentTranscriptSignature, SubmissionVerifier, Variables, WindowRequest,
};

pub struct OpenCodeAgent {
    adapter: Arc<OpenCodeAdapter>,
    facts: AgentFacts,
}

impl OpenCodeAgent {
    #[must_use]
    pub fn new(services: AdapterServices) -> Self {
        Self {
            adapter: Arc::new(OpenCodeAdapter::new(services)),
            facts: Self::declared(),
        }
    }

    /// The adapter itself, for what only OpenCode has.
    #[must_use]
    pub const fn adapter(&self) -> &Arc<OpenCodeAdapter> {
        &self.adapter
    }

    fn declared() -> AgentFacts {
        AgentFacts {
            name: OpenCodeAdapter::NAME,
            display_name: OpenCodeAdapter::DISPLAY_NAME,
            session_type: OpenCodeAdapter::SESSION_TYPE,
            process_names: OpenCodeAdapter::PROCESS_NAMES,
            resume_prompt_delivery: PromptDelivery::Typed,
            fresh_prompt_delivery: None,
            permissions: OpenCodeAdapter::permissions(),
            default_permission: OpenCodeAdapter::DEFAULT_PERMISSION,
            remote_cli_name: Some(OpenCodeAdapter::REMOTE_CLI_NAME),
            remote_files: Some(OpenCodeAdapter::REMOTE_FILES),
            kangentic_mcp: Some(AgentDetectionInfoKangenticMcp::PerSession),
            design_model: None,
            design_effort: None,
            exit_sequence: keys(&OpenCodeAdapter::EXIT_SEQUENCE),
            prompt_end_keys: None,
            hung_turn: None,
            background_commands: None,
            transcript_has_timestamps: true,
            subagent_spawn_tools: &OpenCodeAdapter::SUBAGENT_SPAWN_TOOLS,
            file_change_tools: OpenCodeAdapter::file_change_tools(),
            can_verify_slash_submission: Some(OpenCodeAdapter::CAN_VERIFY_SLASH_SUBMISSION),
            can_escalate_on_verification_failure: Some(
                OpenCodeAdapter::CAN_ESCALATE_ON_VERIFICATION_FAILURE,
            ),
            requires_agent_session_id_for_verification: None,
            pasted_image_native_extensions: &OpenCodeAdapter::PASTED_IMAGE_NATIVE_EXTENSIONS,
            pasted_image_reference_template: None,
            answer_capabilities: Some(OpenCodeAdapter::ANSWER_CAPABILITIES),
            reports_turn_end: OpenCodeAdapter::REPORTS_TURN_END,
            features: &[
                Feature::AnswersFromContext,
                Feature::BuildsEnv,
                Feature::CapturesInteractiveSessionId,
                Feature::ConfiguredModel,
                Feature::CreatesSessionId,
                Feature::DescribesStartupFailure,
                Feature::DiscoversCapabilities,
                Feature::IdentifiesUserSetupFailure,
                Feature::InjectsSettings,
                Feature::ModelDisplayName,
                Feature::ParsesSubagentUsage,
                Feature::ParsesTranscript,
                Feature::ParsesTranscriptWindow,
                Feature::ProbesAuth,
                Feature::ReadsTranscriptPage,
                Feature::RemoteExecution,
                Feature::ReportsCapabilityChanges,
                Feature::ReportsCompaction,
                Feature::ScopesTranscriptReadsByTime,
                Feature::StatsSubagentTranscripts,
                Feature::Summarizes,
                Feature::SupportsWslCli,
                Feature::TakesProjectRelocation,
                Feature::TakesSpawnPluginMajor,
                Feature::TranscriptToolCounts,
                Feature::TranscriptToolResultTokens,
                Feature::TranscriptUsage,
            ],
        }
    }
}

/// The options as the adapters of OpenCode and Goose have them.
pub(super) fn spawn_options(options: &SpawnCommandOptions) -> SpawnOptions<'_> {
    SpawnOptions {
        agent_path: &options.agent_path,
        cwd: &options.cwd,
        project_root: options.project_root.as_deref(),
        permission_mode: options.permission_mode.clone(),
        prompt: options.prompt.as_deref(),
        session_id: options.session_id.as_deref(),
        resume: options.resume,
        non_interactive: options.non_interactive,
        shell: options.shell.as_deref(),
        model: options.model.as_deref(),
        effort: options.effort.as_deref(),
        events_output_path: options.events_output_path.as_deref(),
        pty_session_id: options.pty_session_id.as_deref(),
        cli_target: options.cli_target.as_ref(),
        execution_target: options.execution_target.as_ref(),
        mcp_server_enabled: options.mcp_server_enabled,
        mcp_server_url: options.mcp_server_url.as_deref(),
        mcp_server_token: options.mcp_server_token.as_deref(),
    }
}

pub(super) fn time_window(window: CallWindow) -> TimeWindow {
    TimeWindow {
        since_ms: window.since_ms.map(Number::new),
        until_ms: window.until_ms.map(Number::new),
    }
}

pub(super) fn transcript_input(
    run: &RunTranscript,
    window: CallWindow,
) -> OpenCodeTranscriptInput<'_> {
    OpenCodeTranscriptInput {
        agent_session_id: run.agent_session_id.as_deref(),
        cwd: run.cwd.as_deref(),
        place: run.place.as_ref(),
        window: time_window(window),
    }
}

/// A part of a conversation of OpenCode or Kilo. Its offsets are places in the agent's store, not bytes.
pub(super) fn stored_window(
    parsed: OpenCodeParsedWindow,
    request: WindowRequest,
) -> ParsedTranscriptWindow {
    let window = parsed.window;
    ParsedTranscriptWindow {
        entries: window.entries,
        source_path: parsed.source_path,
        next_byte_offset: window.next_byte_offset,
        total_bytes: window.total_bytes,
        first_byte_offset: window.first_byte_offset,
        end_byte: window.end_byte,
        attributed_message_ids: request.attributed_message_ids,
    }
}

/// What [`AnswerOptions`] borrows from.
pub(super) struct Options {
    retrieval: Option<Retrieval>,
    effort: Option<String>,
    run_directory: Option<String>,
}

impl Options {
    pub(super) fn as_options(
        &self,
        on_event: Option<Box<dyn FnMut(AnswerStreamEvent) + Send>>,
    ) -> AnswerOptions<'_> {
        AnswerOptions {
            retrieval: self.retrieval.as_ref().map(|retrieval| AnswerRetrieval {
                url: &retrieval.url,
                token: &retrieval.token,
            }),
            on_event,
            effort: self.effort.as_deref(),
            run_directory: self.run_directory.as_deref(),
        }
    }
}

/// A question for OpenCode or Kilo.
pub(super) struct Question {
    pub prompt: String,
    pub cli_path: String,
    pub cwd: String,
    pub model: Option<String>,
    pub on_event: Option<Box<dyn FnMut(AnswerStreamEvent) + Send>>,
    pub options: Options,
}

impl From<AnswerRequest> for Question {
    fn from(request: AnswerRequest) -> Self {
        Self {
            prompt: request.prompt,
            cli_path: request.cli_path,
            cwd: request.cwd,
            model: request.model,
            on_event: event_listener(request.on_event),
            options: Options {
                retrieval: request.retrieval,
                effort: request.effort,
                run_directory: request.run_directory,
            },
        }
    }
}

impl RemoteExecution for OpenCodeAgent {
    fn info(&self) -> AgentRemoteExecutionInfo {
        OpenCodeAdapter::remote_execution_info()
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

impl AgentAdapter for OpenCodeAgent {
    detected_by!(invalidate_detection_cache());

    fn live_telemetry_unsupported(&self) -> Option<AgentLiveTelemetryUnsupported> {
        Some(OpenCodeAdapter::live_telemetry_unsupported())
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

    fn probe_auth(&self, cli_path: &str) -> Option<Asked<Option<bool>>> {
        let (adapter, cli_path) = (self.adapter.clone(), cli_path.to_owned());
        Some(waits(async move { adapter.probe_auth(&cli_path).await }))
    }

    fn remote_execution(&self) -> Option<&dyn RemoteExecution> {
        Some(self)
    }

    fn ensure_trust(&self, _working_directory: &str, place: Option<&CliPlace>) -> Asked<()> {
        let (adapter, place) = (self.adapter.clone(), place.cloned());
        waits(async move { adapter.ensure_trust(place.as_ref()).await })
    }

    fn resume_keeps_session_model(&self) -> bool {
        self.adapter.resume_keeps_session_model()
    }

    fn create_session_id(&self, request: CreateSessionRequest) -> Option<Asked<SessionIdCreation>> {
        let adapter = self.adapter.clone();
        Some(waits(async move {
            let server = request.server.as_ref().map(|(server, _)| server);
            adapter
                .create_session_id(&request.cli_path, request.place.as_ref(), server)
                .await
        }))
    }

    fn build_command(&self, options: &SpawnCommandOptions) -> Result<String, Caught> {
        let command = self.adapter.build_command(&spawn_options(options));
        command.map_err(|error| error.caught())
    }

    fn build_env(&self, options: &SpawnCommandOptions) -> Result<Option<Variables>, Caught> {
        let variables = self.adapter.build_env(&spawn_options(options));
        variables.map_err(|error| error.caught())
    }

    fn remove_hooks(&self, directory: &str, session_id: Option<&str>) {
        self.adapter.remove_hooks(directory, session_id);
    }

    fn take_spawn_plugin_major(&self, session_id: &str) -> Option<SpawnPluginMajor> {
        self.adapter.take_spawn_plugin_major(session_id)
    }

    fn detect_first_output(&self, data: &str) -> bool {
        OpenCodeAdapter::detect_first_output(data)
    }

    fn configured_model_from_command(&self, command: &str) -> Option<ConfiguredModel> {
        configured_model!(self.adapter.configured_model_from_command(command))
    }

    fn model_display_name(&self, model_id: &str) -> Option<String> {
        self.adapter.model_display_name(model_id)
    }

    fn describe_startup_failure(&self, final_output: &str) -> Option<String> {
        describe_open_code_startup_failure(final_output).map(str::to_owned)
    }

    fn identify_user_setup_failure(&self, final_output: &str) -> Option<UserSetupMatch> {
        identify_open_code_user_setup_failure(final_output)
    }

    fn submission_verifier(&self, kind: SubmissionContextType) -> Option<SubmissionVerifier> {
        if kind != SubmissionContextType::CommandInjection {
            return None;
        }
        let adapter = self.adapter.clone();
        Some(Arc::new(move |context| {
            let adapter = adapter.clone();
            waits(async move { adapter.verify_submission(&context).await == Some(true) })
        }))
    }

    fn injection_sequence(&self, _change: &SettingsChangeSpec) -> Option<Vec<String>> {
        Some(
            OpenCodeAdapter::INJECTION_SEQUENCE
                .map(str::to_owned)
                .into(),
        )
    }

    fn locate_session_history_file(&self, conversation: Conversation) -> Asked<Option<String>> {
        let adapter = self.adapter.clone();
        blocking(move || {
            let (id, cwd) = (&conversation.agent_session_id, &conversation.cwd);
            adapter.locate_session_history_file(id, cwd, conversation.place.as_ref())
        })
    }

    fn parse_transcript(&self, conversation: Conversation) -> Option<Asked<ParsedTranscript>> {
        let adapter = self.adapter.clone();
        Some(waits(async move {
            let (id, cwd) = (&conversation.agent_session_id, &conversation.cwd);
            let parsed = adapter
                .parse_transcript(id, cwd, conversation.place.as_ref())
                .await;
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
            let range = (window.start_byte, window.max_bytes);
            let parsed =
                adapter.parse_transcript_window(id, cwd, range, conversation.place.as_ref());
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
            let (id, cwd) = (&conversation.agent_session_id, &conversation.cwd);
            adapter.read_transcript_page(id, cwd, &request, conversation.place.as_ref())
        }))
    }

    fn stat_subagent_transcripts(
        &self,
        conversation: &Conversation,
    ) -> Option<SubagentTranscriptSignature> {
        let (id, cwd) = (&conversation.agent_session_id, &conversation.cwd);
        subagent_signature!(
            self.adapter
                .subagent_signature(id, cwd, conversation.place.as_ref())
        )
    }

    fn parse_subagent_usage(
        &self,
        conversation: Conversation,
    ) -> Option<Asked<ParsedSubagentUsage>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            let (id, cwd) = (&conversation.agent_session_id, &conversation.cwd);
            subagent_usage!(adapter.subagent_usage(id, cwd, conversation.place.as_ref()))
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
        let (adapter, question) = (self.adapter.clone(), Question::from(request));
        Some(runs_on(async move {
            let options = question.options.as_options(question.on_event);
            let model = question.model.as_deref();
            adapter
                .summarize(
                    &question.prompt,
                    &question.cli_path,
                    &question.cwd,
                    model,
                    options,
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
