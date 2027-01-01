//! Aider.

use std::sync::Arc;

use kangentic_agent_aider::launch;
use kangentic_agent_aider::{AiderAdapter, AiderServices};
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_launch::accounts::AgentAccountSupport;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_shared_types::{AgentCapabilities, SubmissionContextType, TranscriptUsage};

use super::codex::spawn_options;
use super::convert::usage_listener;
use super::run::{blocking, ready, runs_on, waits};
use super::{
    AgentAdapter, AgentFacts, AnswerRequest, Asked, ConfiguredModel, Conversation, Feature,
    ParsedTranscript, PromptDelivery, RunTranscript, SettingsChangeSpec, SpawnCommandOptions,
    SubmissionVerifier,
};

pub struct AiderAgent {
    adapter: Arc<AiderAdapter>,
    facts: AgentFacts,
}

impl AiderAgent {
    #[must_use]
    pub fn new(services: AiderServices) -> Self {
        Self {
            adapter: Arc::new(AiderAdapter::new(services)),
            facts: Self::declared(),
        }
    }

    /// The adapter itself, for what only Aider has.
    #[must_use]
    pub const fn adapter(&self) -> &Arc<AiderAdapter> {
        &self.adapter
    }

    fn declared() -> AgentFacts {
        AgentFacts {
            name: AiderAdapter::NAME,
            display_name: AiderAdapter::DISPLAY_NAME,
            session_type: AiderAdapter::SESSION_TYPE,
            process_names: AiderAdapter::PROCESS_NAMES,
            resume_prompt_delivery: PromptDelivery::CommandLine,
            fresh_prompt_delivery: None,
            permissions: AiderAdapter::permissions(),
            default_permission: AiderAdapter::DEFAULT_PERMISSION,
            remote_cli_name: Some(AiderAdapter::REMOTE_CLI_NAME),
            remote_files: None,
            kangentic_mcp: None,
            design_model: None,
            design_effort: None,
            exit_sequence: AiderAdapter::exit_sequence(),
            prompt_end_keys: None,
            hung_turn: None,
            background_commands: None,
            transcript_has_timestamps: AiderAdapter::TRANSCRIPT_HAS_TIMESTAMPS,
            subagent_spawn_tools: &[],
            file_change_tools: Vec::new(),
            can_verify_slash_submission: None,
            can_escalate_on_verification_failure: Some(
                AiderAdapter::CAN_ESCALATE_ON_VERIFICATION_FAILURE,
            ),
            requires_agent_session_id_for_verification: Some(
                AiderAdapter::REQUIRES_AGENT_SESSION_ID_FOR_VERIFICATION,
            ),
            pasted_image_native_extensions: &[],
            pasted_image_reference_template: None,
            answer_capabilities: Some(AiderAdapter::answer_capabilities()),
            reports_turn_end: AiderAdapter::REPORTS_TURN_END,
            features: &[
                Feature::Accounts,
                Feature::AnswersFromContext,
                Feature::ConfiguredModel,
                Feature::DiscoversCapabilities,
                Feature::InjectsSettings,
                Feature::ParsesTranscript,
                Feature::SupportsCallerSessionId,
                Feature::SupportsWslCli,
                Feature::TranscriptUsage,
            ],
        }
    }
}

impl AgentAdapter for AiderAgent {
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

    fn accounts(&self) -> Option<AgentAccountSupport> {
        Some(AgentAccountSupport::KeyFile(AiderAdapter::accounts()))
    }

    fn ensure_trust(&self, _working_directory: &str, _place: Option<&CliPlace>) -> Asked<()> {
        ready(())
    }

    fn build_command(&self, options: &SpawnCommandOptions) -> Result<String, Caught> {
        Ok(self.adapter.build_command(&spawn_options(options)))
    }

    fn detect_first_output(&self, data: &str) -> bool {
        AiderAdapter::detects_first_output(data)
    }

    fn configured_model_from_command(&self, command: &str) -> Option<ConfiguredModel> {
        configured_model!(AiderAdapter::configured_model_from_command(command))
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
        let change = settings_change!(launch::SettingsChangeSpec, change);
        Some(AiderAdapter::injection_sequence(&change))
    }

    fn locate_session_history_file(&self, conversation: Conversation) -> Asked<Option<String>> {
        let adapter = self.adapter.clone();
        blocking(move || {
            adapter.locate_session_history_file(&conversation.agent_session_id, &conversation.cwd)
        })
    }

    fn parse_transcript(&self, conversation: Conversation) -> Option<Asked<ParsedTranscript>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            transcript!(adapter.parse_transcript(&conversation.agent_session_id, &conversation.cwd))
        }))
    }

    fn transcript_usage(&self, run: RunTranscript) -> Option<Asked<Option<TranscriptUsage>>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            adapter.transcript_usage(run.agent_session_id.as_deref(), run.cwd.as_deref())
        }))
    }

    fn answer_from_context(&self, request: AnswerRequest) -> Option<Asked<String>> {
        let adapter = self.adapter.clone();
        Some(runs_on(async move {
            let options = launch::AnswerOptions {
                run_directory: request.run_directory,
                on_usage: usage_listener(request.on_usage),
            };
            let model = request.model.as_deref();
            adapter
                .answer_from_context(
                    &request.prompt,
                    &request.cli_path,
                    &request.cwd,
                    model,
                    options,
                )
                .await
        }))
    }
}
