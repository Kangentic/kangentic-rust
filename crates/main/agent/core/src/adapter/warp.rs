//! Warp's Oz CLI.

use std::sync::Arc;

use kangentic_agent_common::agent::cli_target::CliPlace;
use kangentic_agent_launch::accounts::AgentAccountSupport;
use kangentic_agent_warp::WarpAdapter;
use kangentic_agent_warp::startup_failure::identify_warp_user_setup_failure;
use kangentic_agent_warp::warp_adapter::{WARP, configured_model_from_command};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_shared_content::error_reporting::user_configuration_error::UserSetupMatch;
use kangentic_shared_types::{AgentCapabilities, AgentLiveTelemetryUnsupported};

use super::convert::{model_by_id, permission_entries};
use super::droid::spawn_options;
use super::errors::Failure;
use super::facts::keys;
use super::run::ready;
use super::{
    AgentAdapter, AgentFacts, Asked, ConfiguredModel, Conversation, Feature, PromptDelivery,
    SpawnCommandOptions,
};

pub struct WarpAgent {
    adapter: Arc<WarpAdapter>,
    facts: AgentFacts,
}

impl WarpAgent {
    #[must_use]
    pub fn new(adapter: WarpAdapter) -> Self {
        Self {
            facts: Self::declared(),
            adapter: Arc::new(adapter),
        }
    }

    /// The adapter itself, for what only Warp has.
    #[must_use]
    pub const fn adapter(&self) -> &Arc<WarpAdapter> {
        &self.adapter
    }

    fn declared() -> AgentFacts {
        AgentFacts {
            name: WARP.name,
            display_name: WARP.display_name,
            session_type: WARP.session_type,
            process_names: WARP.process_names,
            resume_prompt_delivery: PromptDelivery::NoResume,
            fresh_prompt_delivery: None,
            permissions: permission_entries(WARP.permissions),
            default_permission: WARP.default_permission,
            remote_cli_name: Some(WARP.remote_cli_name),
            remote_files: None,
            kangentic_mcp: Some(WARP.kangentic_mcp),
            design_model: None,
            design_effort: None,
            exit_sequence: keys(WARP.exit_sequence),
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
            answer_capabilities: None,
            reports_turn_end: WARP.reports_turn_end,
            features: &[
                Feature::Accounts,
                Feature::ConfiguredModel,
                Feature::DiscoversCapabilities,
                Feature::IdentifiesUserSetupFailure,
                Feature::SupportsWslCli,
            ],
        }
    }
}

impl AgentAdapter for WarpAgent {
    detected_by!(detector().invalidate_cache());

    fn live_telemetry_unsupported(&self) -> Option<AgentLiveTelemetryUnsupported> {
        Some(self.adapter.live_telemetry_unsupported())
    }

    fn discover_capabilities(
        &self,
        _cli_path: &str,
        _force_refresh: bool,
    ) -> Asked<AgentCapabilities> {
        ready(self.adapter.capabilities())
    }

    fn accounts(&self) -> Option<AgentAccountSupport> {
        Some(AgentAccountSupport::KeyFile(self.adapter.accounts()))
    }

    fn ensure_trust(&self, _working_directory: &str, _place: Option<&CliPlace>) -> Asked<()> {
        ready(())
    }

    fn build_command(&self, options: &SpawnCommandOptions) -> Result<String, Caught> {
        let command = self.adapter.build_command(&spawn_options(options));
        command.map_err(|error| error.caught())
    }

    fn detect_first_output(&self, data: &str) -> bool {
        self.adapter.detect_first_output(data)
    }

    fn configured_model_from_command(&self, command: &str) -> Option<ConfiguredModel> {
        configured_model_from_command(command).map(model_by_id)
    }

    fn identify_user_setup_failure(&self, final_output: &str) -> Option<UserSetupMatch> {
        identify_warp_user_setup_failure(final_output)
    }

    /// Oz keeps no history the app can read.
    fn locate_session_history_file(&self, _conversation: Conversation) -> Asked<Option<String>> {
        ready(None)
    }
}
