//! GitHub Copilot CLI.

use std::sync::Arc;

use kangentic_agent_common::agent::cli_target::CliPlace;
use kangentic_agent_copilot as shared;
use kangentic_agent_copilot::copilot::{COPILOT_REMOTE_SESSION_FILES, CopilotAdapter};
use kangentic_agent_launch::conversation::{
    CallWindow, TranscriptPageRead, TranscriptPageReadRequest,
};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_shared_content::error_reporting::user_configuration_error::UserSetupMatch;
use kangentic_shared_types::{
    AgentCapabilities, AgentDetectionInfoKangenticMcp, RemoteResumeSeed, StoredCliTarget,
    SubmissionContextType, TranscriptToolCounts, TranscriptUsage,
};

use super::convert::{event_listener, usage_model};
use super::errors::Failure;
use super::facts::keys;
use super::run::{blocking, ready, runs_on, waits};
use super::{
    AgentAdapter, AgentFacts, AnswerRequest, Asked, ConfiguredModel, Conversation, Feature,
    ParsedTranscript, PromptDelivery, RunTranscript, SettingsChangeSpec, SpawnCommandOptions,
    SubmissionVerifier,
};

pub struct CopilotAgent {
    adapter: Arc<CopilotAdapter>,
    facts: AgentFacts,
}

impl CopilotAgent {
    #[must_use]
    pub fn new(services: shared::AgentServices) -> Self {
        Self {
            adapter: Arc::new(CopilotAdapter::new(services)),
            facts: Self::declared(),
        }
    }

    /// The adapter itself, for what only Copilot has.
    #[must_use]
    pub const fn adapter(&self) -> &Arc<CopilotAdapter> {
        &self.adapter
    }

    fn declared() -> AgentFacts {
        AgentFacts {
            name: CopilotAdapter::NAME,
            display_name: CopilotAdapter::DISPLAY_NAME,
            session_type: CopilotAdapter::SESSION_TYPE,
            process_names: CopilotAdapter::PROCESS_NAMES,
            resume_prompt_delivery: PromptDelivery::Typed,
            fresh_prompt_delivery: None,
            permissions: CopilotAdapter::permissions(),
            default_permission: CopilotAdapter::DEFAULT_PERMISSION,
            remote_cli_name: Some(CopilotAdapter::REMOTE_CLI_NAME),
            remote_files: Some(CopilotAdapter::REMOTE_FILES),
            kangentic_mcp: Some(AgentDetectionInfoKangenticMcp::PerSession),
            design_model: None,
            design_effort: None,
            exit_sequence: keys(CopilotAdapter::EXIT_SEQUENCE),
            prompt_end_keys: None,
            hung_turn: None,
            background_commands: Some(CopilotAdapter::BACKGROUND_COMMANDS),
            transcript_has_timestamps: true,
            subagent_spawn_tools: &[],
            file_change_tools: Vec::new(),
            can_verify_slash_submission: None,
            can_escalate_on_verification_failure: Some(
                CopilotAdapter::ESCALATES_FAILED_VERIFICATION,
            ),
            requires_agent_session_id_for_verification: Some(
                CopilotAdapter::NEEDS_AGENT_SESSION_ID_TO_VERIFY,
            ),
            pasted_image_native_extensions: &[],
            pasted_image_reference_template: None,
            answer_capabilities: Some(CopilotAdapter::answer_capabilities()),
            reports_turn_end: CopilotAdapter::REPORTS_TURN_END,
            features: &[
                Feature::AnswersFromContext,
                Feature::ConfiguredModel,
                Feature::DiscoversCapabilities,
                Feature::IdentifiesUserSetupFailure,
                Feature::InjectsSettings,
                Feature::LocatesResumeHistoryFile,
                Feature::ModelDisplayName,
                Feature::ParsesTranscript,
                Feature::ReadsTranscriptPage,
                Feature::ReportsCompaction,
                Feature::Summarizes,
                Feature::SupportsCallerSessionId,
                Feature::SupportsWslCli,
                Feature::TakesProjectRelocation,
                Feature::TranscriptToolCounts,
                Feature::TranscriptUsage,
            ],
        }
    }
}

/// The options as the adapters of Copilot, Kimi and Cursor have them.
pub(super) fn spawn_options(options: &SpawnCommandOptions) -> shared::SpawnCommandOptions {
    let permission_mode = options.known_permission_mode();
    let options = options.clone();
    shared::SpawnCommandOptions {
        agent_path: options.agent_path,
        prompt: options.prompt,
        cwd: options.cwd,
        permission_mode,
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
        pty_session_id: options.pty_session_id,
        cli_target: options.cli_target,
    }
}

pub(super) fn settings_change(change: &SettingsChangeSpec) -> shared::SettingsChangeSpec<'_> {
    shared::SettingsChangeSpec {
        model: change.model.as_deref(),
        model_changed: change.model_changed,
        effort: change.effort.as_deref(),
        effort_changed: change.effort_changed,
    }
}

/// What a run is found by, for the crates that share this crate's type.
pub(super) fn transcript_source(run: &RunTranscript) -> shared::TranscriptSource<'_> {
    shared::TranscriptSource {
        transcript_path: run.transcript_path.as_deref(),
        agent_session_id: run.agent_session_id.as_deref(),
        cwd: run.cwd.as_deref(),
        place: run.place.as_ref(),
    }
}

/// A question, for the crates that share this crate's type.
pub(super) struct Question {
    pub prompt: String,
    pub cli_path: String,
    pub cwd: String,
    pub options: shared::AnswerOptions,
}

impl From<AnswerRequest> for Question {
    fn from(request: AnswerRequest) -> Self {
        Self {
            prompt: request.prompt,
            cli_path: request.cli_path,
            cwd: request.cwd,
            options: shared::AnswerOptions {
                model: request.model,
                effort: request.effort,
                retrieval: request.retrieval.map(|retrieval| shared::Retrieval {
                    url: retrieval.url,
                    token: retrieval.token,
                }),
                on_event: event_listener(request.on_event),
                run_directory: request.run_directory,
            },
        }
    }
}

impl AgentAdapter for CopilotAgent {
    detected_by!(invalidate_detection_cache());

    fn discover_capabilities(
        &self,
        cli_path: &str,
        _force_refresh: bool,
    ) -> Asked<AgentCapabilities> {
        let (adapter, cli_path) = (self.adapter.clone(), cli_path.to_owned());
        waits(async move { adapter.discover_capabilities(&cli_path).await })
    }

    fn ensure_trust(&self, _working_directory: &str, _place: Option<&CliPlace>) -> Asked<()> {
        ready(())
    }

    fn build_command(&self, options: &SpawnCommandOptions) -> Result<String, Caught> {
        options.refuse_unknown_mode("mapPermissionMode")?;
        let command = self.adapter.build_command(&spawn_options(options));
        command.map_err(|error| error.caught())
    }

    fn remove_hooks(&self, directory: &str, session_id: Option<&str>) {
        self.adapter.remove_hooks(directory, session_id);
    }

    fn remote_session_files(&self) -> &'static [&'static str] {
        COPILOT_REMOTE_SESSION_FILES
    }

    fn remote_resume_seed(
        &self,
        agent_session_id: &str,
        cli_target: &StoredCliTarget,
        session_directory: &str,
    ) -> Option<RemoteResumeSeed> {
        self.adapter
            .remote_resume_seed(agent_session_id, cli_target, session_directory)
    }

    fn detect_first_output(&self, data: &str) -> bool {
        CopilotAdapter::detect_first_output(data)
    }

    fn configured_model_from_command(&self, command: &str) -> Option<ConfiguredModel> {
        CopilotAdapter::configured_model_from_command(command).map(usage_model)
    }

    fn model_display_name(&self, model_id: &str) -> Option<String> {
        CopilotAdapter::model_display_name(model_id)
    }

    fn identify_user_setup_failure(&self, final_output: &str) -> Option<UserSetupMatch> {
        CopilotAdapter::identify_user_setup_failure(final_output)
    }

    fn submission_verifier(&self, kind: SubmissionContextType) -> Option<SubmissionVerifier> {
        if !CopilotAdapter::verifies_submission(kind) {
            return None;
        }
        let adapter = self.adapter.clone();
        Some(Arc::new(move |context| {
            let adapter = adapter.clone();
            blocking(move || adapter.confirm_submission(&context))
        }))
    }

    fn injection_sequence(&self, change: &SettingsChangeSpec) -> Option<Vec<String>> {
        Some(CopilotAdapter::injection_sequence(settings_change(change)))
    }

    fn locate_session_history_file(&self, conversation: Conversation) -> Asked<Option<String>> {
        let adapter = self.adapter.clone();
        blocking(move || {
            adapter.locate_session_history_file(
                &conversation.agent_session_id,
                &conversation.cwd,
                conversation.place.as_ref(),
                conversation.reported_path.as_deref(),
            )
        })
    }

    /// Always `None`, so a move of the folder is written into Copilot's files before every resume.
    fn locate_resume_history_file(
        &self,
        _conversation: Conversation,
    ) -> Option<Asked<Option<String>>> {
        Some(ready(None))
    }

    fn parse_transcript(&self, conversation: Conversation) -> Option<Asked<ParsedTranscript>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            transcript!(adapter.parse_transcript(
                &conversation.agent_session_id,
                &conversation.cwd,
                conversation.place.as_ref(),
                conversation.reported_path.as_deref(),
            ))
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
                conversation.reported_path.as_deref(),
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
}
