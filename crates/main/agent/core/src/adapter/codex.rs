//! Codex CLI.

use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_agent_codex::codex::startup_failure::{
    codex_names_missing_conversation, codex_names_startup_screen,
    codex_startup_screen_waits_on_user, describe_codex_startup_failure,
    identify_codex_user_setup_failure,
};
use kangentic_agent_codex::codex::{CodexAdapter, CodexServices};
use kangentic_agent_codex::launch;
use kangentic_agent_common::agent::cli_target::CliPlace;
use kangentic_agent_launch::conversation::{
    CallWindow, TranscriptPageRead, TranscriptPageReadRequest,
};
use kangentic_agent_launch::hooks::FileChangeTool;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_shared_content::error_reporting::user_configuration_error::UserSetupMatch;
use kangentic_shared_domain::agent::{BackgroundCommandSource, BackgroundCommandSupport};
use kangentic_shared_types::{
    AgentCapabilities, AgentDetectionInfoKangenticMcp, AgentLaunchOptionInfo, AgentStartupScreen,
    Number, SpawnFolderTrust, SpawnHookTrust, StartupScreenFacts, SubmissionContextType,
    TranscriptToolCounts, TranscriptUsage,
};

use super::run::{blocking, runs_on, waits};
use super::{
    AgentAdapter, AgentFacts, AnswerRequest, Asked, ConfiguredModel, Conversation, Feature,
    ParsedSubagentUsage, ParsedTranscript, PromptDelivery, RunTranscript, SettingsChangeSpec,
    SpawnCommandOptions, SubagentTranscriptSignature, SubmissionVerifier, Variables,
};

pub struct CodexAgent {
    adapter: Arc<CodexAdapter>,
    facts: AgentFacts,
}

impl CodexAgent {
    #[must_use]
    pub fn new(services: CodexServices) -> Self {
        Self {
            adapter: Arc::new(CodexAdapter::new(services)),
            facts: Self::declared(),
        }
    }

    /// The adapter itself, for what only Codex has.
    #[must_use]
    pub const fn adapter(&self) -> &Arc<CodexAdapter> {
        &self.adapter
    }

    fn declared() -> AgentFacts {
        let file_change_tool = |&(tool, path_field): &(&str, &str)| FileChangeTool {
            tool: tool.to_owned(),
            path_field: path_field.to_owned(),
        };
        AgentFacts {
            name: CodexAdapter::NAME,
            display_name: CodexAdapter::DISPLAY_NAME,
            session_type: CodexAdapter::SESSION_TYPE,
            process_names: CodexAdapter::PROCESS_NAMES,
            resume_prompt_delivery: PromptDelivery::CommandLine,
            fresh_prompt_delivery: None,
            permissions: CodexAdapter::permissions(),
            default_permission: CodexAdapter::DEFAULT_PERMISSION,
            remote_cli_name: Some(CodexAdapter::REMOTE_CLI_NAME),
            remote_files: Some(CodexAdapter::remote_files()),
            kangentic_mcp: Some(AgentDetectionInfoKangenticMcp::PerSession),
            design_model: None,
            design_effort: None,
            exit_sequence: CodexAdapter::exit_sequence(),
            prompt_end_keys: None,
            hung_turn: None,
            background_commands: Some(BackgroundCommandSupport {
                source: BackgroundCommandSource::SessionHistory,
                launch_hint: CodexAdapter::BACKGROUND_COMMANDS_LAUNCH_HINT,
            }),
            transcript_has_timestamps: true,
            subagent_spawn_tools: &[CodexAdapter::SUBAGENT_SPAWN_TOOL_NAME],
            file_change_tools: CodexAdapter::FILE_CHANGE_TOOLS
                .iter()
                .map(file_change_tool)
                .collect(),
            can_verify_slash_submission: Some(CodexAdapter::CAN_VERIFY_SLASH_SUBMISSION),
            can_escalate_on_verification_failure: None,
            requires_agent_session_id_for_verification: None,
            pasted_image_native_extensions: CodexAdapter::PASTED_IMAGE_NATIVE_EXTENSIONS,
            pasted_image_reference_template: None,
            answer_capabilities: Some(CodexAdapter::answer_capabilities()),
            reports_turn_end: CodexAdapter::REPORTS_TURN_END,
            features: &[
                Feature::AnswersFromContext,
                Feature::BuildsEnv,
                Feature::CapturesInteractiveSessionId,
                Feature::ConfiguredModel,
                Feature::DescribesStartupFailure,
                Feature::DiscoversCapabilities,
                Feature::IdentifiesUserSetupFailure,
                Feature::InjectsSettings,
                Feature::ModelDisplayName,
                Feature::NamesMissingConversation,
                Feature::NamesStartupScreen,
                Feature::ParsesSubagentUsage,
                Feature::ParsesTranscript,
                Feature::ReadsTranscriptPage,
                Feature::ReportsCompaction,
                Feature::ReportsRateLimits,
                Feature::ScopesTranscriptReadsByTime,
                Feature::StartupScreenWaitsOnUser,
                Feature::StatsSubagentTranscripts,
                Feature::Summarizes,
                Feature::SupportsWslCli,
                Feature::SweepsRemovedFolderTrust,
                Feature::TakesProjectRelocation,
                Feature::TakesSpawnFolderTrust,
                Feature::TakesSpawnHookTrust,
                Feature::TakesWorktreeRemoval,
                Feature::TranscriptToolCounts,
                Feature::TranscriptToolResultTokens,
                Feature::TranscriptUsage,
            ],
        }
    }
}

/// The options as the adapters of Codex and Aider have them.
pub(super) fn spawn_options(options: &SpawnCommandOptions) -> launch::SpawnCommandOptions {
    let permission_mode = options.known_permission_mode();
    let options = options.clone();
    launch::SpawnCommandOptions {
        agent_path: options.agent_path,
        prompt: options.prompt,
        cwd: options.cwd,
        permission_mode,
        project_root: options.project_root,
        session_id: options.session_id,
        resume: options.resume,
        non_interactive: options.non_interactive,
        events_output_path: options.events_output_path,
        shell: options.shell,
        mcp_server_enabled: options.mcp_server_enabled,
        mcp_server_url: options.mcp_server_url,
        mcp_server_token: options.mcp_server_token,
        model: options.model,
        effort: options.effort,
        launch_options: options.launch_options,
        task_process_tag: options.task_process_tag,
        pty_session_id: options.pty_session_id,
        cli_target: options.cli_target,
    }
}

impl AgentAdapter for CodexAgent {
    detected_by!(invalidate_detection_cache());

    fn launch_options(&self) -> Vec<AgentLaunchOptionInfo> {
        CodexAdapter::launch_options()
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
        // A `codex exec` has flags for every mode.
        if !options.non_interactive {
            options.refuse_unknown_mode("mapPermissionMode")?;
        }
        Ok(self.adapter.build_command(&spawn_options(options)))
    }

    fn build_env(&self, options: &SpawnCommandOptions) -> Result<Option<Variables>, Caught> {
        Ok(CodexAdapter::build_env(&spawn_options(options)))
    }

    fn remove_hooks(&self, directory: &str, session_id: Option<&str>) {
        self.adapter.remove_hooks(directory, session_id);
    }

    fn take_spawn_hook_trust(&self, session_id: &str) -> Option<SpawnHookTrust> {
        self.adapter.take_spawn_hook_trust(session_id)
    }

    fn take_spawn_folder_trust(&self, session_id: &str) -> Option<SpawnFolderTrust> {
        self.adapter.take_spawn_folder_trust(session_id)
    }

    fn detect_first_output(&self, data: &str) -> bool {
        CodexAdapter::detects_first_output(data)
    }

    fn configured_model_from_command(&self, command: &str) -> Option<ConfiguredModel> {
        configured_model!(self.adapter.configured_model_from_command(command))
    }

    fn model_display_name(&self, model_id: &str) -> Option<String> {
        self.adapter.model_display_name(model_id)
    }

    fn describe_startup_failure(&self, final_output: &str) -> Option<String> {
        describe_codex_startup_failure(final_output)
    }

    fn identify_user_setup_failure(&self, final_output: &str) -> Option<UserSetupMatch> {
        identify_codex_user_setup_failure(final_output)
    }

    fn names_missing_conversation(&self, final_output: &str, agent_session_id: &str) -> bool {
        codex_names_missing_conversation(final_output, agent_session_id)
    }

    fn names_startup_screen(&self, final_output: &str) -> Option<AgentStartupScreen> {
        codex_names_startup_screen(final_output)
    }

    fn startup_screen_waits_on_user(
        &self,
        screen: AgentStartupScreen,
        facts: &StartupScreenFacts,
    ) -> Option<bool> {
        Some(codex_startup_screen_waits_on_user(screen, facts))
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
        Some(self.adapter.injection_sequence(&change))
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
            adapter.transcript_usage(run.agent_session_id.as_deref(), run.place.as_ref())
        }))
    }

    fn transcript_tool_counts(
        &self,
        run: RunTranscript,
        window: CallWindow,
    ) -> Option<Asked<Option<TranscriptToolCounts>>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            adapter.transcript_tool_counts(
                run.agent_session_id.as_deref(),
                window,
                run.place.as_ref(),
            )
        }))
    }

    fn transcript_tool_result_tokens(
        &self,
        run: RunTranscript,
        window: CallWindow,
    ) -> Option<Asked<Option<IndexMap<String, Number>>>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            let id = run.agent_session_id.as_deref();
            let tokens = adapter.transcript_tool_result_tokens(id, window, run.place.as_ref())?;
            let count =
                |(tool, tokens): (String, serde_json::Value)| Some((tool, tokens.as_f64()?.into()));
            Some(tokens.into_iter().filter_map(count).collect())
        }))
    }

    fn summarize(&self, request: AnswerRequest) -> Option<Asked<String>> {
        let adapter = self.adapter.clone();
        Some(runs_on(async move {
            let (model, effort) = (request.model.as_deref(), request.effort.as_deref());
            adapter
                .summarize(
                    &request.prompt,
                    &request.cli_path,
                    &request.cwd,
                    model,
                    effort,
                )
                .await
        }))
    }

    fn answer_from_context(&self, request: AnswerRequest) -> Option<Asked<String>> {
        let adapter = self.adapter.clone();
        Some(runs_on(async move {
            let (model, effort) = (request.model.as_deref(), request.effort.as_deref());
            adapter
                .answer_from_context(
                    &request.prompt,
                    &request.cli_path,
                    &request.cwd,
                    model,
                    effort,
                )
                .await
        }))
    }

    fn on_project_relocated(&self, old_path: &str, new_path: &str) -> Option<Asked<()>> {
        let adapter = self.adapter.clone();
        let (old_path, new_path) = (old_path.to_owned(), new_path.to_owned());
        Some(waits(async move {
            adapter.on_project_relocated(&old_path, &new_path).await;
        }))
    }

    fn on_worktree_removed(
        &self,
        worktree_path: &str,
        place: Option<&CliPlace>,
    ) -> Option<Asked<()>> {
        let adapter = self.adapter.clone();
        let (path, place) = (worktree_path.to_owned(), place.cloned());
        Some(waits(async move {
            adapter.on_worktree_removed(&path, place.as_ref()).await;
        }))
    }

    fn sweep_removed_folder_trust(&self) -> Option<Asked<usize>> {
        let adapter = self.adapter.clone();
        Some(waits(
            async move { adapter.sweep_removed_folder_trust().await },
        ))
    }
}
