//! Cursor CLI.

use std::sync::Arc;

use kangentic_agent_common::agent::cli_target::CliPlace;
use kangentic_agent_cursor::CursorAdapter;
use kangentic_agent_cursor::{self as shared, AgentServices};
use kangentic_agent_launch::accounts::AgentAccountSupport;
use kangentic_agent_launch::conversation::{TranscriptPageRead, TranscriptPageReadRequest};
use kangentic_agent_launch::launch::{CreateSessionRequest, FreshLaunch, FreshSessionAgent};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_shared_content::error_reporting::user_configuration_error::UserSetupMatch;
use kangentic_shared_types::{
    AgentCapabilities, AgentDetectionInfoKangenticMcp, PermissionMode, SessionIdCreation,
    SessionUsagePatch,
};

use super::convert::usage_model;
use super::copilot::{Question, settings_change, spawn_options};
use super::facts::keys;
use super::run::{blocking, may_fail, runs_on, waits};
use super::{
    AgentAdapter, AgentFacts, AnswerRequest, Asked, ConfiguredModel, Conversation, Feature,
    ParsedTranscript, PromptDelivery, SessionAttachRequest, SessionAttachment, SettingsChangeSpec,
    SpawnCommandOptions, Variables,
};

pub struct CursorAgent {
    adapter: Arc<CursorAdapter>,
    facts: AgentFacts,
}

impl CursorAgent {
    #[must_use]
    pub fn new(services: AgentServices) -> Self {
        Self {
            adapter: Arc::new(CursorAdapter::new(services)),
            facts: Self::declared(),
        }
    }

    /// The adapter itself, for what only Cursor has.
    #[must_use]
    pub const fn adapter(&self) -> &Arc<CursorAdapter> {
        &self.adapter
    }

    fn declared() -> AgentFacts {
        AgentFacts {
            name: CursorAdapter::NAME,
            display_name: CursorAdapter::DISPLAY_NAME,
            session_type: CursorAdapter::SESSION_TYPE,
            process_names: &[],
            resume_prompt_delivery: PromptDelivery::Typed,
            fresh_prompt_delivery: None,
            permissions: CursorAdapter::permissions(),
            default_permission: CursorAdapter::DEFAULT_PERMISSION,
            remote_cli_name: Some(CursorAdapter::REMOTE_CLI_NAME),
            remote_files: Some(CursorAdapter::REMOTE_FILES),
            kangentic_mcp: Some(AgentDetectionInfoKangenticMcp::PerSession),
            design_model: None,
            design_effort: None,
            exit_sequence: keys(CursorAdapter::EXIT_SEQUENCE),
            prompt_end_keys: None,
            hung_turn: None,
            background_commands: None,
            transcript_has_timestamps: CursorAdapter::TRANSCRIPT_HAS_TIMESTAMPS,
            subagent_spawn_tools: &[],
            file_change_tools: Vec::new(),
            can_verify_slash_submission: None,
            can_escalate_on_verification_failure: None,
            requires_agent_session_id_for_verification: None,
            pasted_image_native_extensions: &[],
            pasted_image_reference_template: None,
            answer_capabilities: Some(CursorAdapter::answer_capabilities()),
            reports_turn_end: CursorAdapter::REPORTS_TURN_END,
            features: &[
                Feature::Accounts,
                Feature::AnswersFromContext,
                Feature::AttachesToSession,
                Feature::BuildsEnv,
                Feature::ConfiguredModel,
                Feature::CreatesSessionId,
                Feature::DiscoversCapabilities,
                Feature::IdentifiesUserSetupFailure,
                Feature::InjectsSettings,
                Feature::KangenticMcpBlockedReason,
                Feature::ParsesTranscript,
                Feature::ReadsTranscriptPage,
                Feature::ReportsCompaction,
                Feature::ReportsLaunchSessionId,
                Feature::Summarizes,
                Feature::SupportsWslCli,
                Feature::UsageFromOutput,
            ],
        }
    }
}

/// The options as Cursor's crate has them. The original starts Cursor on any mode but its three interactive ones as
/// it does on `dontAsk`, one it does not know included.
fn own_options(options: &SpawnCommandOptions) -> shared::SpawnCommandOptions {
    shared::SpawnCommandOptions {
        permission_mode: options
            .permission_mode
            .known()
            .unwrap_or(PermissionMode::DontAsk),
        ..spawn_options(options)
    }
}

impl AgentAdapter for CursorAgent {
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
        Some(CursorAdapter::accounts())
    }

    fn ensure_trust(&self, _working_directory: &str, _place: Option<&CliPlace>) -> Asked<()> {
        let adapter = self.adapter.clone();
        waits(async move { adapter.ensure_trust().await })
    }

    fn create_session_id(&self, request: CreateSessionRequest) -> Option<Asked<SessionIdCreation>> {
        Some(may_fail(FreshSessionAgent::create_session_id(
            &*self.adapter,
            request,
        )))
    }

    fn reports_launch_session_id(&self, launch: &FreshLaunch) -> bool {
        FreshSessionAgent::reports_launch_session_id(&*self.adapter, launch)
    }

    fn kangentic_mcp_blocked_reason(
        &self,
        working_directory: &str,
        _place: Option<&CliPlace>,
    ) -> Option<String> {
        self.adapter.kangentic_mcp_blocked_reason(working_directory)
    }

    fn build_command(&self, options: &SpawnCommandOptions) -> Result<String, Caught> {
        Ok(self.adapter.build_command(&own_options(options)))
    }

    fn build_env(&self, options: &SpawnCommandOptions) -> Result<Option<Variables>, Caught> {
        Ok(self.adapter.build_env(&own_options(options)))
    }

    fn remove_hooks(&self, directory: &str, session_id: Option<&str>) {
        self.adapter.remove_hooks(directory, session_id);
    }

    fn detect_first_output(&self, data: &str) -> bool {
        CursorAdapter::detect_first_output(data)
    }

    fn configured_model_from_command(&self, command: &str) -> Option<ConfiguredModel> {
        self.adapter
            .configured_model_from_command(command)
            .map(usage_model)
    }

    fn identify_user_setup_failure(&self, final_output: &str) -> Option<UserSetupMatch> {
        CursorAdapter::identify_user_setup_failure(final_output)
    }

    fn usage_from_output(&self, data: &str) -> Option<SessionUsagePatch> {
        self.adapter.usage_from_output(data)
    }

    fn attach_session(&self, request: SessionAttachRequest) -> Option<SessionAttachment> {
        let apply_usage = request.apply_usage;
        Some(Box::new(self.adapter.attach_session(
            &request.session_id,
            request.taking_back,
            Box::new(move |usage| apply_usage(usage)),
        )))
    }

    fn injection_sequence(&self, change: &SettingsChangeSpec) -> Option<Vec<String>> {
        Some(self.adapter.injection_sequence(settings_change(change)))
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
}
