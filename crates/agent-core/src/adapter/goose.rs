//! Goose CLI.

use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli_target::CliPlace;
use kangentic_agent_launch::conversation::{CallWindow, TranscriptPageRead, TranscriptPageReadRequest};
use kangentic_agents_opencode_goose::goose::{GooseAdapter, GooseTranscriptInput};
use kangentic_agents_opencode_goose::spawn::AdapterServices;
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_shared_types::{
    AgentCapabilities, AgentDetectionInfoKangenticMcp, Number, TranscriptToolCounts, TranscriptUsage,
};

use super::convert::model_by_id;
use super::errors::Failure;
use super::facts::keys;
use super::opencode::{spawn_options, time_window};
use super::run::{blocking, ready, runs_on};
use super::{
    AgentAdapter, AgentFacts, AnswerRequest, Asked, ConfiguredModel, Conversation, Feature, ParsedTranscript,
    PromptDelivery, RunTranscript, SessionAttachRequest, SessionAttachment, SpawnCommandOptions, Variables,
};

pub struct GooseAgent {
    adapter: Arc<GooseAdapter>,
    facts: AgentFacts,
}

impl GooseAgent {
    #[must_use]
    pub fn new(services: AdapterServices) -> Self {
        Self {
            adapter: Arc::new(GooseAdapter::new(services)),
            facts: Self::declared(),
        }
    }

    /// The adapter itself, for what only Goose has.
    #[must_use]
    pub const fn adapter(&self) -> &Arc<GooseAdapter> {
        &self.adapter
    }

    #[must_use]
    pub fn declared() -> AgentFacts {
        AgentFacts {
            name: GooseAdapter::NAME,
            display_name: GooseAdapter::DISPLAY_NAME,
            session_type: GooseAdapter::SESSION_TYPE,
            process_names: GooseAdapter::PROCESS_NAMES,
            resume_prompt_delivery: PromptDelivery::CommandLine,
            fresh_prompt_delivery: None,
            permissions: GooseAdapter::permissions(),
            default_permission: GooseAdapter::DEFAULT_PERMISSION,
            remote_cli_name: Some(GooseAdapter::REMOTE_CLI_NAME),
            remote_files: Some(GooseAdapter::REMOTE_FILES),
            launch_options: Vec::new(),
            kangentic_mcp: Some(AgentDetectionInfoKangenticMcp::PerSession),
            design_model: None,
            design_effort: None,
            exit_sequence: keys(&GooseAdapter::EXIT_SEQUENCE),
            prompt_end_keys: None,
            hung_turn: None,
            background_commands: None,
            transcript_has_timestamps: true,
            subagent_spawn_tools: &[],
            file_change_tools: GooseAdapter::file_change_tools(),
            can_verify_slash_submission: None,
            can_escalate_on_verification_failure: None,
            requires_agent_session_id_for_verification: None,
            live_telemetry_unsupported: None,
            pasted_image_native_extensions: &[],
            pasted_image_reference_template: Some(GooseAdapter::PASTED_IMAGE_REFERENCE_TEMPLATE),
            answer_capabilities: Some(GooseAdapter::ANSWER_CAPABILITIES),
            reports_turn_end: GooseAdapter::REPORTS_TURN_END,
            features: &[
                Feature::AnswersFromContext,
                Feature::AttachesToSession,
                Feature::BuildsEnv,
                Feature::ConfiguredModel,
                Feature::DiscoversCapabilities,
                Feature::ParsesTranscript,
                Feature::ReadsTranscriptPage,
                Feature::ScopesTranscriptReadsByTime,
                Feature::Summarizes,
                Feature::SupportsCallerSessionId,
                Feature::SupportsWslCli,
                Feature::TranscriptToolCounts,
                Feature::TranscriptToolResultTokens,
                Feature::TranscriptUsage,
            ],
        }
    }
}

fn transcript_input(run: &RunTranscript, window: CallWindow) -> GooseTranscriptInput<'_> {
    GooseTranscriptInput {
        agent_session_id: run.agent_session_id.as_deref(),
        place: run.place.as_ref(),
        window: time_window(window),
    }
}

impl AgentAdapter for GooseAgent {
    detected_by!(invalidate_detection_cache());

    fn discover_capabilities(&self, _cli_path: &str, _force_refresh: bool) -> Asked<AgentCapabilities> {
        ready(GooseAdapter::capabilities())
    }

    fn ensure_trust(&self, _working_directory: &str, _place: Option<&CliPlace>) -> Asked<()> {
        ready(())
    }

    fn build_command(&self, options: &SpawnCommandOptions) -> Result<String, Caught> {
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
        GooseAdapter::detect_first_output(data)
    }

    fn configured_model_from_command(&self, command: &str) -> Option<ConfiguredModel> {
        GooseAdapter::configured_model_from_command(command).map(model_by_id)
    }

    fn attach_session(&self, request: SessionAttachRequest) -> Option<SessionAttachment> {
        let apply_usage = request.apply_usage;
        let attachment = self
            .adapter
            .attach_session(&request.session_id, move |usage| apply_usage(usage));
        Some(Box::new(attachment))
    }

    fn locate_session_history_file(&self, conversation: Conversation) -> Asked<Option<String>> {
        let adapter = self.adapter.clone();
        blocking(move || {
            adapter.locate_session_history_file(&conversation.agent_session_id, conversation.place.as_ref())
        })
    }

    fn parse_transcript(&self, conversation: Conversation) -> Option<Asked<ParsedTranscript>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            let parsed =
                adapter.parse_transcript(&conversation.agent_session_id, conversation.place.as_ref());
            ParsedTranscript {
                entries: Arc::new(parsed.entries),
                source_path: parsed.source_path,
                total_position: parsed.total_position,
            }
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
                .answer_from_context(request.prompt, &request.cli_path, &request.cwd, model)
                .await
        }))
    }
}
