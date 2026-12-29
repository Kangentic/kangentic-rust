//! Droid.

use std::sync::Arc;

use kangentic_agent_common::agent::cli_target::CliPlace;
use kangentic_agent_droid::DroidAdapter;
use kangentic_agent_droid::adapter::{self as shared, HeadlessModel};
use kangentic_agent_droid::droid_adapter::{DROID, DROID_REMOTE_FILES, DROID_REMOTE_SESSION_FILES};
use kangentic_agent_droid::hook_manager::droid_file_change_tools;
use kangentic_agent_droid::startup_failure::identify_droid_user_setup_failure;
use kangentic_agent_launch::accounts::AgentAccountSupport;
use kangentic_agent_launch::conversation::{TranscriptPageRead, TranscriptPageReadRequest};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_shared_content::error_reporting::user_configuration_error::UserSetupMatch;
use kangentic_shared_types::{AgentCapabilities, AgentLiveTelemetryUnsupported};

use super::convert::permission_entries;
use super::facts::keys;
use super::run::{blocking, ready, runs_on, waits};
use super::{
    AgentAdapter, AgentFacts, AnswerRequest, Asked, Conversation, Feature, ParsedTranscript,
    PromptDelivery, SettingsChangeSpec, SpawnCommandOptions, Variables,
};

pub struct DroidAgent {
    adapter: Arc<DroidAdapter>,
    facts: AgentFacts,
}

impl DroidAgent {
    #[must_use]
    pub fn new(adapter: DroidAdapter) -> Self {
        Self {
            facts: Self::declared(&adapter),
            adapter: Arc::new(adapter),
        }
    }

    /// The adapter itself, for what only Droid has.
    #[must_use]
    pub const fn adapter(&self) -> &Arc<DroidAdapter> {
        &self.adapter
    }

    fn declared(adapter: &DroidAdapter) -> AgentFacts {
        AgentFacts {
            name: DROID.name,
            display_name: DROID.display_name,
            session_type: DROID.session_type,
            process_names: DROID.process_names,
            resume_prompt_delivery: PromptDelivery::CommandLine,
            fresh_prompt_delivery: None,
            permissions: permission_entries(DROID.permissions),
            default_permission: DROID.default_permission,
            remote_cli_name: Some(DROID.remote_cli_name),
            remote_files: Some(DROID_REMOTE_FILES),
            kangentic_mcp: Some(DROID.kangentic_mcp),
            design_model: None,
            design_effort: None,
            exit_sequence: keys(DROID.exit_sequence),
            prompt_end_keys: None,
            hung_turn: None,
            background_commands: None,
            transcript_has_timestamps: true,
            subagent_spawn_tools: &[],
            file_change_tools: droid_file_change_tools(),
            can_verify_slash_submission: None,
            can_escalate_on_verification_failure: None,
            requires_agent_session_id_for_verification: None,
            pasted_image_native_extensions: &[],
            pasted_image_reference_template: None,
            answer_capabilities: Some(adapter.answer_capabilities()),
            reports_turn_end: DROID.reports_turn_end,
            features: &[
                Feature::Accounts,
                Feature::AnswersFromContext,
                Feature::BuildsEnv,
                Feature::CapturesInteractiveSessionId,
                Feature::DiscoversCapabilities,
                Feature::IdentifiesUserSetupFailure,
                Feature::InjectsSettings,
                Feature::ParsesTranscript,
                Feature::ReadsTranscriptPage,
                Feature::ReportsAgentStart,
                Feature::ReportsCompaction,
                Feature::Summarizes,
                Feature::SupportsWslCli,
                Feature::TakesProjectRelocation,
                Feature::TakesSystemPrompt,
            ],
        }
    }
}

/// The options as the adapters of Droid and Warp have them.
pub(super) fn spawn_options(options: &SpawnCommandOptions) -> shared::SpawnCommandOptions {
    let permission_mode = options.known_permission_mode();
    let options = options.clone();
    shared::SpawnCommandOptions {
        agent_path: options.agent_path,
        task_id: options.task_id,
        prompt: options.prompt,
        cwd: options.cwd,
        permission_mode,
        session_id: options.session_id,
        resume: options.resume,
        status_output_path: options.status_output_path,
        events_output_path: options.events_output_path,
        capture_prompt_text: options.capture_prompt_text,
        shell: options.shell,
        mcp_server_enabled: options.mcp_server_enabled,
        mcp_server_url: options.mcp_server_url,
        mcp_server_token: options.mcp_server_token,
        browser_automation_enabled: options.browser_automation_enabled,
        model: options.model,
        pty_session_id: options.pty_session_id,
        system_prompt: options.system_prompt,
        edit_folders: options.edit_folders,
        cli_target: options.cli_target,
    }
}

impl AgentAdapter for DroidAgent {
    detected_by!(detector().invalidate_cache());

    fn live_telemetry_unsupported(&self) -> Option<AgentLiveTelemetryUnsupported> {
        Some(self.adapter.live_telemetry_unsupported())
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

    fn accounts(&self) -> Option<AgentAccountSupport> {
        Some(AgentAccountSupport::KeyFile(self.adapter.accounts()))
    }

    fn ensure_trust(&self, _working_directory: &str, _place: Option<&CliPlace>) -> Asked<()> {
        ready(())
    }

    fn build_command(&self, options: &SpawnCommandOptions) -> Result<String, Caught> {
        Ok(self.adapter.build_command(&spawn_options(options)))
    }

    fn build_env(&self, options: &SpawnCommandOptions) -> Result<Option<Variables>, Caught> {
        Ok(self.adapter.build_env(&spawn_options(options)))
    }

    fn remove_hooks(&self, directory: &str, session_id: Option<&str>) {
        self.adapter.remove_hooks(directory, session_id);
    }

    fn remote_session_files(&self) -> &'static [&'static str] {
        &DROID_REMOTE_SESSION_FILES
    }

    fn detect_first_output(&self, data: &str) -> bool {
        self.adapter.detect_first_output(data)
    }

    fn identify_user_setup_failure(&self, final_output: &str) -> Option<UserSetupMatch> {
        identify_droid_user_setup_failure(final_output)
    }

    /// Droid takes no model or effort in a running session, so nothing is typed.
    fn injection_sequence(&self, _change: &SettingsChangeSpec) -> Option<Vec<String>> {
        Some(Vec::new())
    }

    fn locate_session_history_file(&self, conversation: Conversation) -> Asked<Option<String>> {
        let adapter = self.adapter.clone();
        waits(async move {
            let (id, cwd) = (&conversation.agent_session_id, &conversation.cwd);
            adapter
                .locate_session_history_file(id, cwd, conversation.place.as_ref())
                .await
        })
    }

    fn parse_transcript(&self, conversation: Conversation) -> Option<Asked<ParsedTranscript>> {
        let adapter = self.adapter.clone();
        Some(blocking(move || {
            let (id, cwd) = (&conversation.agent_session_id, &conversation.cwd);
            let parsed = adapter.parse_transcript(id, cwd, conversation.place.as_ref());
            ParsedTranscript {
                entries: Arc::new(parsed.entries),
                source_path: Some(parsed.source_path),
                total_position: None,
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
            let (id, cwd) = (&conversation.agent_session_id, &conversation.cwd);
            adapter.read_transcript_page(id, cwd, &request, conversation.place.as_ref())
        }))
    }

    fn summarize(&self, request: AnswerRequest) -> Option<Asked<String>> {
        let adapter = self.adapter.clone();
        Some(runs_on(async move {
            let choice = HeadlessModel {
                model: request.model.as_deref(),
                effort: request.effort.as_deref(),
            };
            adapter
                .summarize(&request.prompt, &request.cli_path, &request.cwd, choice)
                .await
        }))
    }

    fn answer_from_context(&self, request: AnswerRequest) -> Option<Asked<String>> {
        let adapter = self.adapter.clone();
        Some(runs_on(async move {
            let choice = HeadlessModel {
                model: request.model.as_deref(),
                effort: request.effort.as_deref(),
            };
            adapter
                .answer_from_context(&request.prompt, &request.cli_path, &request.cwd, choice)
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
