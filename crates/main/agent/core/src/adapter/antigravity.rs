//! Antigravity CLI.

use std::sync::Arc;

use kangentic_agent_antigravity::antigravity::startup::{
    identify_user_setup_failure, names_startup_screen, startup_screen_waits_on_user,
};
use kangentic_agent_antigravity::antigravity::{AntigravityAdapter, session_text};
use kangentic_agent_antigravity::spawn::{
    self, AdapterServices, AnswerOptions, SpawnOptions as AgentSpawnOptions,
};
use kangentic_agent_common::agent::answer_session::AnswerSession;
use kangentic_agent_common::agent::cli_target::CliPlace;
use kangentic_agent_launch::conversation::{
    CallWindow, TranscriptPageRead, TranscriptPageReadRequest,
};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_shared_content::error_reporting::user_configuration_error::UserSetupMatch;
use kangentic_shared_types::{
    AgentCapabilities, AgentDetectionInfoKangenticMcp, AgentLiveTelemetryUnsupported,
    AgentStartupScreen, StartupScreenFacts, SubmissionContext, SubmissionContextType,
    TranscriptToolCounts,
};

use super::convert::{session_event_listener, usage_listener};
use super::errors::Failure;
use super::facts::keys;
use super::run::{blocking, runs_on, waits};
use super::{
    AgentAdapter, AgentFacts, AnswerRequest, AnswerSessionInput, Asked, ConfiguredModel,
    Conversation, Feature, ParsedTranscript, PromptDelivery, RunTranscript, SettingsChangeSpec,
    SpawnCommandOptions, SubmissionVerifier, Variables,
};

pub struct AntigravityAgent {
    adapter: Arc<AntigravityAdapter>,
    services: AdapterServices,
    facts: AgentFacts,
}

impl AntigravityAgent {
    #[must_use]
    pub fn new(services: AdapterServices) -> Self {
        Self {
            adapter: Arc::new(AntigravityAdapter::new(services.clone())),
            services,
            facts: Self::declared(),
        }
    }

    /// The adapter itself, for what only Antigravity has.
    #[must_use]
    pub const fn adapter(&self) -> &Arc<AntigravityAdapter> {
        &self.adapter
    }

    fn declared() -> AgentFacts {
        AgentFacts {
            name: AntigravityAdapter::NAME,
            display_name: AntigravityAdapter::DISPLAY_NAME,
            session_type: AntigravityAdapter::SESSION_TYPE,
            process_names: AntigravityAdapter::PROCESS_NAMES,
            resume_prompt_delivery: PromptDelivery::CommandLine,
            fresh_prompt_delivery: None,
            permissions: AntigravityAdapter::permissions(),
            default_permission: AntigravityAdapter::DEFAULT_PERMISSION,
            remote_cli_name: Some(AntigravityAdapter::REMOTE_CLI_NAME),
            remote_files: Some(AntigravityAdapter::REMOTE_FILES),
            kangentic_mcp: Some(AgentDetectionInfoKangenticMcp::PerSession),
            design_model: None,
            design_effort: None,
            exit_sequence: keys(&AntigravityAdapter::EXIT_SEQUENCE),
            prompt_end_keys: None,
            hung_turn: None,
            background_commands: None,
            transcript_has_timestamps: true,
            subagent_spawn_tools: &[],
            file_change_tools: AntigravityAdapter::file_change_tools(),
            can_verify_slash_submission: Some(AntigravityAdapter::CAN_VERIFY_SLASH_SUBMISSION),
            can_escalate_on_verification_failure: Some(
                AntigravityAdapter::CAN_ESCALATE_ON_VERIFICATION_FAILURE,
            ),
            requires_agent_session_id_for_verification: None,
            pasted_image_native_extensions: &[],
            pasted_image_reference_template: None,
            answer_capabilities: Some(AntigravityAdapter::answer_capabilities()),
            reports_turn_end: AntigravityAdapter::REPORTS_TURN_END,
            features: &[
                Feature::AnswersFromContext,
                Feature::BuildsEnv,
                Feature::CapturesInteractiveSessionId,
                Feature::ConfiguredModel,
                Feature::DiscoversCapabilities,
                Feature::IdentifiesUserSetupFailure,
                Feature::InjectsSettings,
                Feature::KangenticMcpMissesFirstTurn,
                Feature::NamesStartupScreen,
                Feature::OpensAnswerSession,
                Feature::ParsesTranscript,
                Feature::ReadsTranscriptPage,
                Feature::ReportsRateLimits,
                Feature::StartupScreenWaitsOnUser,
                Feature::Summarizes,
                Feature::SupportsWslCli,
                Feature::TakesProjectRelocation,
                Feature::TakesWorktreeRemoval,
                Feature::TranscriptToolCounts,
            ],
        }
    }
}

/// The options as the adapters of Antigravity and Qwen have them.
pub(super) fn spawn_options(options: &SpawnCommandOptions) -> AgentSpawnOptions<'_> {
    AgentSpawnOptions {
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
        status_output_path: options.status_output_path.as_deref(),
        events_output_path: options.events_output_path.as_deref(),
        pty_session_id: options.pty_session_id.as_deref(),
        cli_target: options.cli_target.as_ref(),
        mcp_server_enabled: options.mcp_server_enabled,
        mcp_server_url: options.mcp_server_url.as_deref(),
        mcp_server_token: options.mcp_server_token.as_deref(),
        capture_prompt_text: options.capture_prompt_text,
    }
}

impl AgentAdapter for AntigravityAgent {
    detected_by!(invalidate_detection_cache());

    fn live_telemetry_unsupported(&self) -> Option<AgentLiveTelemetryUnsupported> {
        Some(AntigravityAdapter::live_telemetry_unsupported())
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
        Ok(AntigravityAdapter::build_env(&spawn_options(options)))
    }

    fn remove_hooks(&self, directory: &str, session_id: Option<&str>) {
        self.adapter.remove_hooks(directory, session_id);
    }

    fn remote_session_files(&self) -> &'static [&'static str] {
        AntigravityAdapter::REMOTE_SESSION_FILES
    }

    fn detect_first_output(&self, data: &str) -> bool {
        AntigravityAdapter::detect_first_output(data)
    }

    fn configured_model_from_command(&self, command: &str) -> Option<ConfiguredModel> {
        configured_model!(session_text::configured_model_from_command(command))
    }

    fn identify_user_setup_failure(&self, final_output: &str) -> Option<UserSetupMatch> {
        identify_user_setup_failure(final_output)
    }

    fn names_startup_screen(&self, final_output: &str) -> Option<AgentStartupScreen> {
        names_startup_screen(final_output)
    }

    fn startup_screen_waits_on_user(
        &self,
        screen: AgentStartupScreen,
        _facts: &StartupScreenFacts,
    ) -> Option<bool> {
        Some(startup_screen_waits_on_user(screen))
    }

    fn submission_verifier(&self, kind: SubmissionContextType) -> Option<SubmissionVerifier> {
        if kind != SubmissionContextType::CommandInjection {
            return None;
        }
        let (adapter, clock) = (self.adapter.clone(), self.services.detection.clock.clone());
        Some(Arc::new(move |context| {
            let (adapter, clock) = (adapter.clone(), clock.clone());
            blocking(move || {
                let SubmissionContext::CommandInjection {
                    text,
                    agent_session_id,
                    cli_target,
                    sent_at,
                    ..
                } = context
                else {
                    return false;
                };
                let sent_at = sent_at.unwrap_or_else(|| clock.now_ms().into()).get();
                let target = cli_target.flatten();
                adapter.was_submitted(agent_session_id.as_deref(), target.as_ref(), &text, sent_at)
            })
        }))
    }

    fn injection_sequence(&self, change: &SettingsChangeSpec) -> Option<Vec<String>> {
        let change = settings_change!(spawn::SettingsChangeSpec, change);
        Some(session_text::injection_sequence(&change))
    }

    fn locate_session_history_file(&self, conversation: Conversation) -> Asked<Option<String>> {
        let adapter = self.adapter.clone();
        waits(async move {
            adapter
                .locate_session_history_file(
                    &conversation.agent_session_id,
                    conversation.place.as_ref(),
                )
                .await
        })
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

    fn transcript_tool_counts(
        &self,
        run: RunTranscript,
        _window: CallWindow,
    ) -> Option<Asked<Option<TranscriptToolCounts>>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            adapter.transcript_tool_counts(
                run.transcript_path.as_deref(),
                run.agent_session_id.as_deref(),
                run.place.as_ref(),
            )
        }))
    }

    fn summarize(&self, request: AnswerRequest) -> Option<Asked<String>> {
        let adapter = self.adapter.clone();
        Some(runs_on(async move {
            let options = AnswerOptions {
                model: request.model.as_deref(),
                effort: request.effort.as_deref(),
                on_event: None,
                on_usage: usage_listener(request.on_usage),
            };
            adapter
                .summarize(&request.prompt, &request.cli_path, options)
                .await
        }))
    }

    fn answer_from_context(&self, request: AnswerRequest) -> Option<Asked<String>> {
        let adapter = self.adapter.clone();
        Some(runs_on(async move {
            let options = AnswerOptions {
                model: request.model.as_deref(),
                effort: request.effort.as_deref(),
                on_event: session_event_listener(request.on_event),
                on_usage: usage_listener(request.on_usage),
            };
            adapter
                .answer_from_context(&request.prompt, &request.cli_path, &request.cwd, options)
                .await
        }))
    }

    fn open_answer_session(
        &self,
        input: AnswerSessionInput,
    ) -> Option<Result<Arc<dyn AnswerSession>, Caught>> {
        let (model, effort) = (input.model.as_deref(), input.effort.as_deref());
        let session = self
            .adapter
            .open_answer_session(&input.cli_path, &input.cwd, model, effort);
        Some(session.map_err(|error| error.caught()))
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
