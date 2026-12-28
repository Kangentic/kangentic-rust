//! Ollama.

use std::sync::Arc;

use kangentic_agent_common::agent::cli_target::CliPlace;
use kangentic_agent_ollama::OllamaAdapter;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_shared_types::{AgentCapabilities, AgentLiveTelemetryUnsupported};

use super::claude::{settings_change, spawn_options};
use super::facts::keys;
use super::run::{ready, runs_on, waits};
use super::{
    AgentAdapter, AgentFacts, AnswerRequest, Asked, ConfiguredModel, Conversation, Feature,
    PromptDelivery, SettingsChangeSpec, SpawnCommandOptions,
};

pub struct OllamaAgent {
    adapter: Arc<OllamaAdapter>,
    facts: AgentFacts,
}

impl OllamaAgent {
    #[must_use]
    pub fn new(adapter: OllamaAdapter) -> Self {
        Self {
            adapter: Arc::new(adapter),
            facts: Self::declared(),
        }
    }

    /// The adapter itself, for what only Ollama has.
    #[must_use]
    pub const fn adapter(&self) -> &Arc<OllamaAdapter> {
        &self.adapter
    }

    fn declared() -> AgentFacts {
        AgentFacts {
            name: OllamaAdapter::NAME,
            display_name: OllamaAdapter::DISPLAY_NAME,
            session_type: OllamaAdapter::SESSION_TYPE,
            process_names: &[],
            resume_prompt_delivery: PromptDelivery::NoResume,
            fresh_prompt_delivery: None,
            permissions: OllamaAdapter::permissions(),
            default_permission: OllamaAdapter::DEFAULT_PERMISSION,
            remote_cli_name: Some(OllamaAdapter::REMOTE_CLI_NAME),
            remote_files: None,
            kangentic_mcp: None,
            design_model: None,
            design_effort: None,
            exit_sequence: keys(&OllamaAdapter::EXIT_SEQUENCE),
            prompt_end_keys: None,
            hung_turn: None,
            background_commands: None,
            transcript_has_timestamps: true,
            subagent_spawn_tools: &[],
            file_change_tools: Vec::new(),
            can_verify_slash_submission: None,
            can_escalate_on_verification_failure: None,
            requires_agent_session_id_for_verification: None,
            pasted_image_native_extensions: &[],
            pasted_image_reference_template: None,
            answer_capabilities: Some(OllamaAdapter::ANSWER_CAPABILITIES),
            reports_turn_end: OllamaAdapter::REPORTS_TURN_END,
            features: &[
                Feature::AnswersFromContext,
                Feature::ConfiguredModel,
                Feature::DiscoversCapabilities,
                Feature::InjectsSettings,
                Feature::SupportsWslCli,
            ],
        }
    }
}

impl AgentAdapter for OllamaAgent {
    detected_by!(invalidate_detection_cache());

    fn live_telemetry_unsupported(&self) -> Option<AgentLiveTelemetryUnsupported> {
        Some(OllamaAdapter::live_telemetry_unsupported())
    }

    fn discover_capabilities(
        &self,
        cli_path: &str,
        _force_refresh: bool,
    ) -> Asked<AgentCapabilities> {
        let (adapter, cli_path) = (self.adapter.clone(), cli_path.to_owned());
        waits(async move { adapter.discover_capabilities(&cli_path).await })
    }

    fn ensure_trust(&self, _working_directory: &str, _place: Option<&CliPlace>) -> Asked<()> {
        let adapter = self.adapter.clone();
        waits(async move { adapter.ensure_trust().await })
    }

    fn build_command(&self, options: &SpawnCommandOptions) -> Result<String, Caught> {
        Ok(self.adapter.build_command(&spawn_options(options)))
    }

    fn detect_first_output(&self, data: &str) -> bool {
        OllamaAdapter::detect_first_output(data)
    }

    fn configured_model_from_command(&self, command: &str) -> Option<ConfiguredModel> {
        configured_model!(OllamaAdapter::configured_model_from_command(command))
    }

    fn injection_sequence(&self, change: &SettingsChangeSpec) -> Option<Vec<String>> {
        Some(OllamaAdapter::injection_sequence(&settings_change(change)))
    }

    /// Ollama keeps no history of a chat.
    fn locate_session_history_file(&self, _conversation: Conversation) -> Asked<Option<String>> {
        ready(None)
    }

    fn answer_from_context(&self, request: AnswerRequest) -> Option<Asked<String>> {
        let adapter = self.adapter.clone();
        Some(runs_on(async move {
            let (model, effort) = (request.model.as_deref(), request.effort.as_deref());
            adapter
                .answer_from_context(
                    request.prompt,
                    &request.cli_path,
                    &request.cwd,
                    model,
                    effort,
                )
                .await
        }))
    }
}
