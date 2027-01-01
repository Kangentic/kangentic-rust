//! Claude Code.

use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_agent_claude::claude::background::background_sessions::{
    StopBackgroundSession, claude_background_session_of, resolve_claude_resumable_session_id,
};
use kangentic_agent_claude::claude::model_display_name::{
    configured_model_from_claude_command, humanize_claude_model_id,
};
use kangentic_agent_claude::claude::plan::plan_tool_approval::may_approve_claude_plan_tool;
use kangentic_agent_claude::claude::transcript::file_change_tools::claude_file_change_tools;
use kangentic_agent_claude::claude::transcript::transcript_locator::ClaudeTranscriptQuery;
use kangentic_agent_claude_sessions::adapter as claude;
use kangentic_agent_claude_sessions::claude::adapter::CommandInjection;
use kangentic_agent_claude_sessions::claude::answers::{self, ClaudeRunOptions};
use kangentic_agent_claude_sessions::claude::conversation_gone::{
    claude_running_home_may_hold, prove_claude_conversation_gone,
    prove_claude_conversation_gone_on_host,
};
use kangentic_agent_claude_sessions::claude::queued_user_messages;
use kangentic_agent_claude_sessions::claude::resume_transcript::describe_claude_resume_transcript;
use kangentic_agent_claude_sessions::claude::startup_failure::{
    claude_names_missing_conversation, claude_names_startup_screen, claude_prompt_holding_keys,
    describe_claude_startup_failure, identify_claude_user_setup_failure,
};
use kangentic_agent_claude_sessions::claude::{ClaudeAdapter, ClaudeServices};
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::artifact_publishing::ArtifactPublishing;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, RunVariables};
use kangentic_agent_common::agent::prompt::answer_session::AnswerSession;
use kangentic_agent_launch::accounts::AgentAccountSupport;
use kangentic_agent_launch::conversation::{
    CallWindow, TranscriptPageRead, TranscriptPageReadRequest,
};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_error_reporting::user_configuration_error::UserSetupMatch;
use kangentic_pty_lifecycle::terminal_submit::InjectionVerifyMode;
use kangentic_shared_domain::agent::{BackgroundCommandSource, BackgroundCommandSupport};
use kangentic_shared_types::{
    AgentCapabilities, AgentStartupScreen, ExitSequenceStep, Number, RendererChoiceSource,
    ResumeTranscriptFacts, SubmissionContext, SubmissionContextCommandInjectionMode,
    SubmissionContextType, TranscriptToolCounts, TranscriptUsage,
};

use super::errors::Failure;
use super::facts::pause;
use super::run::{blocking, may_fail, runs_on, waits};
use super::{
    AgentAdapter, AgentFacts, AnswerRequest, AnswerSessionInput, Asked, BackgroundSession,
    CapabilitiesListener, ConfiguredModel, Conversation, ConversationProof, Feature,
    GoneConversation, GoneConversationOnHost, HungTurnSpec, ParsedSubagentUsage, ParsedTranscript,
    ParsedTranscriptWindow, PromptDelivery, QueuedUserMessage, Retrieval, RunTranscript,
    SettingsChangeSpec, SpawnCommandOptions, SubagentTranscriptSignature, SubmissionVerifier,
    Variables, WindowRequest,
};

pub struct ClaudeAgent {
    adapter: Arc<ClaudeAdapter>,
    machine: kangentic_agent_claude::Machine,
    cli: Arc<kangentic_agent_claude::claude::launch::cli_run::ClaudeCli>,
    facts: AgentFacts,
}

impl ClaudeAgent {
    #[must_use]
    pub fn new(services: ClaudeServices) -> Self {
        Self {
            machine: services.machine.clone(),
            cli: services.cli.clone(),
            adapter: Arc::new(ClaudeAdapter::new(services)),
            facts: Self::declared(),
        }
    }

    /// The adapter itself, for what only Claude has.
    #[must_use]
    pub const fn adapter(&self) -> &Arc<ClaudeAdapter> {
        &self.adapter
    }

    /// The facts, which need no adapter.
    fn declared() -> AgentFacts {
        AgentFacts {
            name: ClaudeAdapter::NAME,
            display_name: ClaudeAdapter::DISPLAY_NAME,
            session_type: ClaudeAdapter::SESSION_TYPE,
            process_names: &ClaudeAdapter::PROCESS_NAMES,
            resume_prompt_delivery: PromptDelivery::CommandLine,
            fresh_prompt_delivery: None,
            permissions: ClaudeAdapter::permissions(),
            default_permission: ClaudeAdapter::DEFAULT_PERMISSION,
            remote_cli_name: Some(ClaudeAdapter::REMOTE_CLI_NAME),
            remote_files: None,
            kangentic_mcp: Some(ClaudeAdapter::KANGENTIC_MCP),
            design_model: Some(ClaudeAdapter::DESIGN_MODEL),
            design_effort: Some(ClaudeAdapter::DESIGN_EFFORT),
            exit_sequence: exit_steps(&ClaudeAdapter::EXIT_SEQUENCE),
            prompt_end_keys: Some(ClaudeAdapter::PROMPT_END_KEYS),
            hung_turn: Some(HungTurnSpec {
                quiet_limit_ms: ClaudeAdapter::HUNG_TURN_QUIET_LIMIT.as_secs() * 1000,
                interrupt_keys: ClaudeAdapter::HUNG_TURN_INTERRUPT_KEYS,
            }),
            background_commands: Some(BackgroundCommandSupport {
                source: BackgroundCommandSource::Hooks,
                launch_hint: ClaudeAdapter::BACKGROUND_COMMANDS_LAUNCH_HINT,
            }),
            transcript_has_timestamps: true,
            subagent_spawn_tools: &[ClaudeAdapter::SUBAGENT_SPAWN_TOOL],
            file_change_tools: claude_file_change_tools(),
            can_verify_slash_submission: None,
            can_escalate_on_verification_failure: None,
            requires_agent_session_id_for_verification: None,
            pasted_image_native_extensions: &ClaudeAdapter::PASTED_IMAGE_NATIVE_EXTENSIONS,
            pasted_image_reference_template: Some(ClaudeAdapter::PASTED_IMAGE_REFERENCE_TEMPLATE),
            answer_capabilities: Some(ClaudeAdapter::answer_capabilities()),
            reports_turn_end: ClaudeAdapter::REPORTS_TURN_END,
            features: &[
                Feature::Accounts,
                Feature::AnswersFromContext,
                Feature::ApprovesPlanTools,
                Feature::ArtifactPublishing,
                Feature::BuildsEnv,
                Feature::ConfiguredModel,
                Feature::DeclinesExternalImports,
                Feature::DeliversSessionStartContext,
                Feature::DescribesResumeTranscript,
                Feature::DescribesStartupFailure,
                Feature::DiscoversCapabilities,
                Feature::FindsBackgroundSession,
                Feature::FirstPromptMayBeTyped,
                Feature::IdentifiesUserSetupFailure,
                Feature::InjectsSettings,
                Feature::LocatesResumeHistoryFile,
                Feature::ModelDisplayName,
                Feature::NamesMissingConversation,
                Feature::NamesStartupScreen,
                Feature::OpensAnswerSession,
                Feature::ParsesSubagentUsage,
                Feature::ParsesTranscript,
                Feature::ParsesTranscriptWindow,
                Feature::PromptHoldingKeys,
                Feature::ProvesConversationGone,
                Feature::ProvesConversationGoneOnHost,
                Feature::ReadsQueuedUserMessages,
                Feature::ReadsTranscriptPage,
                Feature::ReportsAgentStart,
                Feature::ReportsCapabilityChanges,
                Feature::ReportsCompaction,
                Feature::ReportsRateLimits,
                Feature::ResolvesResumableSessionId,
                Feature::RestoresPermissionModeOnResume,
                Feature::RunningHomeMayHoldConversation,
                Feature::RunsCallsInOrder,
                Feature::ScopesTranscriptReadsByTime,
                Feature::StatedPermissionModeWinsOnResume,
                Feature::StatsSubagentTranscripts,
                Feature::StopsBackgroundSession,
                Feature::Summarizes,
                Feature::SupportsCallerSessionId,
                Feature::SupportsPlanAutoApproval,
                Feature::SupportsReadOnlyLaunch,
                Feature::SupportsReadableDirectories,
                Feature::SupportsWslCli,
                Feature::SweepsRemovedFolderTrust,
                Feature::TakesProjectRelocation,
                Feature::TakesSystemPrompt,
                Feature::TakesWorktreeRemoval,
                Feature::TranscriptToolCounts,
                Feature::TranscriptToolResultTokens,
                Feature::TranscriptToolResultsWritten,
                Feature::TranscriptUsage,
            ],
        }
    }
}

pub(super) fn exit_steps(steps: &[claude::ExitStep]) -> Vec<ExitSequenceStep> {
    steps
        .iter()
        .map(|step| match step {
            claude::ExitStep::Keys(keys) => ExitSequenceStep::Keys((*keys).to_owned()),
            claude::ExitStep::Wait(time) => {
                pause(u32::try_from(time.as_millis()).unwrap_or(u32::MAX))
            }
        })
        .collect()
}

/// The options as the adapters of Claude, Kilo and Ollama have them.
pub(super) fn spawn_options(options: &SpawnCommandOptions) -> claude::SpawnCommandOptions {
    let account_folder = options
        .folder_account()
        .and_then(|account| account.env.get("CLAUDE_CONFIG_DIR").cloned());
    let options = options.clone();
    claude::SpawnCommandOptions {
        agent_path: options.agent_path,
        prompt: options.prompt,
        cwd: options.cwd,
        project_root: options.project_root,
        permission_mode: options.permission_mode,
        session_id: options.session_id,
        resume: options.resume,
        non_interactive: options.non_interactive,
        status_output_path: options.status_output_path,
        events_output_path: options.events_output_path,
        capture_prompt_text: options.capture_prompt_text,
        shell: options.shell,
        mcp_server_enabled: options.mcp_server_enabled,
        mcp_server_url: options.mcp_server_url,
        mcp_server_token: options.mcp_server_token,
        model: options.model,
        effort: options.effort,
        keep_session_permission_mode: options.keep_session_permission_mode,
        bypass_available: options.bypass_available,
        skip_bypass_warning: options.skip_bypass_warning,
        browser_automation_enabled: options.browser_automation_enabled,
        system_prompt: options.system_prompt,
        readable_directories: options.readable_directories,
        edit_folders: options.edit_folders,
        account_folder,
        session_start_context: options.session_start_context,
        read_only: options.read_only,
        execution_target: options.execution_target,
        cli_target: options.cli_target,
    }
}

pub(super) fn settings_change(change: &SettingsChangeSpec) -> claude::SettingsChangeSpec {
    claude::SettingsChangeSpec {
        model: change.model.clone(),
        model_changed: change.model_changed,
        effort: change.effort.clone(),
        effort_changed: change.effort_changed,
    }
}

fn query(conversation: Conversation) -> ClaudeTranscriptQuery {
    ClaudeTranscriptQuery {
        agent_session_id: conversation.agent_session_id,
        cwd: conversation.cwd,
        place: conversation.place,
        reported_path: conversation.reported_path,
    }
}

fn account_variables(variables: Variables) -> RunVariables {
    let set = |(name, value)| (name, Some(value));
    variables.into_iter().map(set).collect()
}

fn retrieval(retrieval: Retrieval) -> answers::Retrieval {
    answers::Retrieval {
        url: retrieval.url,
        token: retrieval.token,
    }
}

impl AgentAdapter for ClaudeAgent {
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

    fn on_capabilities_changed(&self, listener: CapabilitiesListener) {
        self.adapter.on_capabilities_changed(listener);
    }

    fn accounts(&self) -> Option<AgentAccountSupport> {
        Some(AgentAccountSupport::Folder(Box::new(
            self.adapter.accounts(),
        )))
    }

    fn artifact_publishing(&self) -> Option<Arc<dyn ArtifactPublishing>> {
        Some(Arc::new(self.adapter.artifact_publishing()))
    }

    fn ensure_trust(&self, working_directory: &str, place: Option<&CliPlace>) -> Asked<()> {
        let adapter = self.adapter.clone();
        let (folder, place) = (working_directory.to_owned(), place.cloned());
        may_fail(async move { adapter.ensure_trust(&folder, place.as_ref()).await })
    }

    fn first_prompt_may_be_typed(&self, options: &SpawnCommandOptions) -> bool {
        self.adapter
            .first_prompt_may_be_typed(&spawn_options(options))
    }

    fn renderer_choice_source(
        &self,
        options: &SpawnCommandOptions,
    ) -> Option<RendererChoiceSource> {
        Some(self.adapter.renderer_choice_source(&spawn_options(options)))
    }

    fn build_command(&self, options: &SpawnCommandOptions) -> Result<String, Caught> {
        let command = self.adapter.build_command(&spawn_options(options));
        command.map_err(|error| error.caught())
    }

    fn build_env(&self, options: &SpawnCommandOptions) -> Result<Option<Variables>, Caught> {
        Ok(Some(self.adapter.build_env(&spawn_options(options))))
    }

    fn remove_hooks(&self, directory: &str, _session_id: Option<&str>) {
        self.adapter.remove_hooks(directory);
    }

    fn detect_first_output(&self, data: &str) -> bool {
        ClaudeAdapter::detect_first_output(data)
    }

    fn configured_model_from_command(&self, command: &str) -> Option<ConfiguredModel> {
        configured_model!(configured_model_from_claude_command(command))
    }

    fn model_display_name(&self, model_id: &str) -> Option<String> {
        humanize_claude_model_id(model_id)
    }

    fn describe_startup_failure(&self, final_output: &str) -> Option<String> {
        describe_claude_startup_failure(final_output)
    }

    fn identify_user_setup_failure(&self, final_output: &str) -> Option<UserSetupMatch> {
        identify_claude_user_setup_failure(final_output)
    }

    fn names_missing_conversation(&self, final_output: &str, agent_session_id: &str) -> bool {
        claude_names_missing_conversation(final_output, agent_session_id)
    }

    fn names_startup_screen(&self, final_output: &str) -> Option<AgentStartupScreen> {
        claude_names_startup_screen(final_output)
    }

    fn prompt_holding_keys(&self, screen: &str) -> Option<&'static str> {
        claude_prompt_holding_keys(screen)
    }

    fn may_approve_plan_tool(&self, tool_name: &str) -> bool {
        may_approve_claude_plan_tool(tool_name)
    }

    fn submission_verifier(&self, kind: SubmissionContextType) -> Option<SubmissionVerifier> {
        if kind != SubmissionContextType::CommandInjection {
            return None;
        }
        let adapter = self.adapter.clone();
        Some(Arc::new(move |context| {
            let adapter = adapter.clone();
            blocking(move || {
                injection(context).is_some_and(|injection| adapter.verify_command(&injection))
            })
        }))
    }

    fn injection_sequence(&self, change: &SettingsChangeSpec) -> Option<Vec<String>> {
        Some(self.adapter.injection_sequence(&settings_change(change)))
    }

    /// Measured for a console's close on Windows and a hangup on Linux. macOS was not.
    fn console_close_is_graceful(&self, platform: Platform) -> bool {
        matches!(platform, Platform::Windows | Platform::Linux)
    }

    fn locate_session_history_file(&self, conversation: Conversation) -> Asked<Option<String>> {
        let locator = self.adapter.locator().clone();
        blocking(move || locator.find(&query(conversation)))
    }

    /// Only where a resume of Claude's own looks, so a history under an old folder's name is still moved.
    fn locate_resume_history_file(
        &self,
        conversation: Conversation,
    ) -> Option<Asked<Option<String>>> {
        let locator = self.adapter.locator().clone();
        let query = query(Conversation {
            reported_path: None,
            ..conversation
        });
        Some(blocking(move || locator.find_resume(&query)))
    }

    fn running_home_may_hold_conversation(
        &self,
        agent_session_id: &str,
        place: Option<&CliPlace>,
    ) -> Option<Asked<bool>> {
        let machine = self.machine.clone();
        let (id, place) = (agent_session_id.to_owned(), place.cloned());
        Some(blocking(move || {
            claude_running_home_may_hold(&machine, &id, place.as_ref())
        }))
    }

    fn stop_background_session(&self, session: BackgroundSession) -> Option<Asked<bool>> {
        let cli = self.cli.clone();
        Some(waits(async move {
            let stop = StopBackgroundSession {
                agent_session_id: &session.agent_session_id,
                cli_path: &session.cli_path,
                env: session.env.as_ref(),
            };
            stop.stop(&cli).await
        }))
    }

    fn decline_external_instruction_imports(&self, project_root: &str) -> Option<Asked<()>> {
        let (adapter, root) = (self.adapter.clone(), project_root.to_owned());
        Some(may_fail(async move {
            adapter
                .trust()
                .decline_external_claude_md_imports(&root)
                .await
        }))
    }

    fn background_session_of(&self, conversation: Conversation) -> Option<Asked<Option<String>>> {
        let locator = self.adapter.locator().clone();
        Some(blocking(move || {
            let Conversation {
                agent_session_id,
                cwd,
                place,
                ..
            } = conversation;
            claude_background_session_of(&locator, &agent_session_id, &cwd, place.as_ref())
        }))
    }

    fn resolve_resumable_session_id(&self, conversation: Conversation) -> Option<Asked<String>> {
        let locator = self.adapter.locator().clone();
        Some(blocking(move || {
            let Conversation {
                agent_session_id,
                cwd,
                place,
                ..
            } = conversation;
            resolve_claude_resumable_session_id(&locator, &agent_session_id, &cwd, place.as_ref())
        }))
    }

    fn prove_conversation_gone(
        &self,
        conversation: GoneConversation,
    ) -> Option<Asked<ConversationProof>> {
        let (machine, locator) = (self.machine.clone(), self.adapter.locator().clone());
        Some(blocking(move || {
            prove_claude_conversation_gone(
                &machine,
                &locator,
                &conversation.agent_session_id,
                &conversation.reported_paths,
                &conversation.cwd,
                conversation.place.as_ref(),
            )
            .into()
        }))
    }

    fn prove_conversation_gone_on_host(
        &self,
        conversation: GoneConversationOnHost,
    ) -> Option<Asked<bool>> {
        Some(waits(async move {
            prove_claude_conversation_gone_on_host(
                &conversation.agent_session_id,
                &conversation.reported_host_paths,
                &conversation.place,
            )
            .await
        }))
    }

    fn describe_resume_transcript(
        &self,
        transcript_path: &str,
        cwd: &str,
        place: Option<&CliPlace>,
    ) -> Option<Asked<ResumeTranscriptFacts>> {
        let (machine, locator) = (self.machine.clone(), self.adapter.locator().clone());
        let (path, cwd, place) = (transcript_path.to_owned(), cwd.to_owned(), place.cloned());
        Some(blocking(move || {
            describe_claude_resume_transcript(&machine, &locator, &path, &cwd, place.as_ref())
        }))
    }

    fn parse_transcript(&self, conversation: Conversation) -> Option<Asked<ParsedTranscript>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            let parsed = adapter.parse_transcript(&query(conversation));
            ParsedTranscript {
                entries: parsed.entries,
                source_path: Some(parsed.source_path),
                total_position: None,
            }
        }))
    }

    fn parse_transcript_window(
        &self,
        conversation: Conversation,
        mut window: WindowRequest,
    ) -> Option<Asked<ParsedTranscriptWindow>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            let parsed = adapter.parse_transcript_window(
                &query(conversation),
                window.start_byte,
                window.max_bytes,
                &mut window.attributed_message_ids,
            );
            ParsedTranscriptWindow {
                entries: parsed.entries,
                source_path: Some(parsed.source_path),
                next_byte_offset: parsed.next_byte_offset,
                total_bytes: parsed.total_bytes,
                first_byte_offset: parsed.first_byte_offset,
                end_byte: parsed.end_byte,
                attributed_message_ids: window.attributed_message_ids,
            }
        }))
    }

    fn read_queued_user_messages(
        &self,
        conversation: Conversation,
        start_byte: u64,
    ) -> Option<Asked<Option<Vec<QueuedUserMessage>>>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            let messages = adapter.read_queued_user_messages(&query(conversation), start_byte)?;
            let message = |message: queued_user_messages::QueuedUserMessage| QueuedUserMessage {
                text: message.text,
                ts: message.ts,
            };
            Some(messages.into_iter().map(message).collect())
        }))
    }

    fn read_transcript_page(
        &self,
        conversation: Conversation,
        request: TranscriptPageReadRequest,
    ) -> Option<Asked<TranscriptPageRead>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            adapter.read_transcript_page(&query(conversation), &request)
        }))
    }

    fn stat_subagent_transcripts(
        &self,
        conversation: &Conversation,
    ) -> Option<SubagentTranscriptSignature> {
        subagent_signature!(
            self.adapter
                .subagent_signature(&query(conversation.clone()))
        )
    }

    fn parse_subagent_usage(
        &self,
        conversation: Conversation,
    ) -> Option<Asked<ParsedSubagentUsage>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            subagent_usage!(adapter.subagent_usage(&query(conversation)))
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

    fn transcript_tool_results_written(
        &self,
        run: RunTranscript,
        tool_use_id: &str,
    ) -> Option<Asked<Option<bool>>> {
        let (adapter, tool_use_id) = (self.adapter.clone(), tool_use_id.to_owned());
        Some(waits(async move {
            adapter
                .transcript_tool_results_written(run.as_input(), &tool_use_id)
                .await
        }))
    }

    fn summarize(&self, request: AnswerRequest) -> Option<Asked<String>> {
        let adapter = self.adapter.clone();
        Some(runs_on(async move {
            let options = ClaudeRunOptions {
                model: request.model,
                effort: request.effort,
                retrieval: None,
                on_event: None,
                on_usage: request.on_usage,
                account_env: account_variables(request.account_env),
                run_directory: request.run_directory,
            };
            let answers = adapter.answers();
            answers
                .summarize(&request.prompt, &request.cli_path, &request.cwd, options)
                .await
        }))
    }

    fn answer_from_context(&self, request: AnswerRequest) -> Option<Asked<String>> {
        let adapter = self.adapter.clone();
        Some(runs_on(async move {
            let options = ClaudeRunOptions {
                model: request.model,
                effort: request.effort,
                retrieval: request.retrieval.map(retrieval),
                on_event: request.on_event,
                on_usage: request.on_usage,
                account_env: account_variables(request.account_env),
                run_directory: request.run_directory,
            };
            let answers = adapter.answers();
            answers
                .answer_from_context(&request.prompt, &request.cli_path, &request.cwd, options)
                .await
        }))
    }

    fn open_answer_session(
        &self,
        input: AnswerSessionInput,
    ) -> Option<Result<Arc<dyn AnswerSession>, Caught>> {
        let session = self
            .adapter
            .answers()
            .open_session(answers::AnswerSessionInput {
                cli_path: input.cli_path,
                cwd: input.cwd,
                run_directory: input.run_directory,
                model: input.model,
                effort: input.effort,
                retrieval: input.retrieval.map(retrieval),
                account_env: account_variables(input.account_env),
            });
        Some(session.map_err(|error| error.caught()))
    }

    fn on_project_relocated(&self, old_path: &str, new_path: &str) -> Option<Asked<()>> {
        let adapter = self.adapter.clone();
        let (old_path, new_path) = (old_path.to_owned(), new_path.to_owned());
        Some(may_fail(async move {
            adapter.on_project_relocated(&old_path, &new_path).await
        }))
    }

    fn on_worktree_removed(
        &self,
        worktree_path: &str,
        place: Option<&CliPlace>,
    ) -> Option<Asked<()>> {
        let adapter = self.adapter.clone();
        let (path, place) = (worktree_path.to_owned(), place.cloned());
        Some(may_fail(async move {
            adapter.on_worktree_removed(&path, place.as_ref()).await
        }))
    }

    fn sweep_removed_folder_trust(&self) -> Option<Asked<usize>> {
        let adapter = self.adapter.clone();
        Some(may_fail(async move {
            adapter.trust().sweep_removed_folder_entries().await
        }))
    }
}

/// `None` for a paste, which the prompt hook already tells of.
fn injection(context: SubmissionContext) -> Option<CommandInjection> {
    match context {
        SubmissionContext::Paste => None,
        SubmissionContext::CommandInjection {
            text,
            agent_session_id,
            cwd,
            cli_target,
            transcript_path,
            sent_at,
            mode,
        } => Some(CommandInjection {
            text,
            agent_session_id,
            cwd,
            cli_target: cli_target.flatten(),
            transcript_path: transcript_path.flatten(),
            sent_at_ms: sent_at.and_then(Number::as_i64),
            mode: mode.map(|mode| match mode {
                SubmissionContextCommandInjectionMode::CommandMatch => {
                    InjectionVerifyMode::CommandMatch
                }
                SubmissionContextCommandInjectionMode::Submitted => InjectionVerifyMode::Submitted,
            }),
        }),
    }
}
