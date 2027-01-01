//! One agent as the lists show it.

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::agent_detector::AgentInfo;
use kangentic_agent_launch::launch::{
    ConversationResume, TurnMessageReading, WorkflowAgentFacts, can_be_workflow_agent,
    can_read_turn_user_messages,
};
use kangentic_shared_types::{AgentDetectionInfo, AgentDetectionInfoKangenticMcp};

use super::CliRead;
use crate::adapter::{AgentAdapter, AgentFacts, Feature, PromptDelivery};
use crate::registry::AgentRegistry;

/// What decides whether the agent can plan a workflow.
#[must_use]
pub fn workflow_agent_facts(facts: &AgentFacts) -> WorkflowAgentFacts {
    WorkflowAgentFacts {
        has_mcp_per_session: facts.kangentic_mcp
            == Some(AgentDetectionInfoKangenticMcp::PerSession),
        mcp_misses_first_turn: facts.has(Feature::KangenticMcpMissesFirstTurn),
        types_fresh_prompt: facts.fresh_prompt_delivery == Some(PromptDelivery::Typed),
        resume: ConversationResume {
            supports_caller_session_id: facts.has(Feature::SupportsCallerSessionId),
            captures_interactive_session_id: facts.has(Feature::CapturesInteractiveSessionId),
            creates_session_id: facts.has(Feature::CreatesSessionId),
        },
    }
}

fn reads_user_messages(facts: &AgentFacts) -> bool {
    can_read_turn_user_messages(TurnMessageReading {
        parses_transcript_window: facts.has(Feature::ParsesTranscriptWindow),
        // Every agent has it.
        locates_session_history_file: true,
        reads_queued_user_messages: facts.has(Feature::ReadsQueuedUserMessages),
    })
}

/// `None` for an empty list, which the original's adapters leave out.
fn listed<T>(list: Vec<T>) -> Option<Vec<T>> {
    (!list.is_empty()).then_some(list)
}

/// `adapterFacts`: what the adapter declares, wherever its CLI is looked for. The CLI is not found yet.
pub(super) fn declared(adapter: &dyn AgentAdapter) -> AgentDetectionInfo {
    let facts = adapter.facts();
    let owned = |text: &&str| (*text).to_owned();
    AgentDetectionInfo {
        name: facts.name.to_owned(),
        display_name: facts.display_name.to_owned(),
        found: false,
        path: None,
        version: None,
        cli_target: None,
        detection_error: None,
        unsupported_target: None,
        supports_wsl_cli: Some(facts.has(Feature::SupportsWslCli)),
        host_id: None,
        host_status: None,
        unsupported_on_host: None,
        authenticated: None,
        permissions: facts.permissions.clone(),
        default_permission: facts.default_permission.into(),
        live_telemetry_unsupported: adapter.live_telemetry_unsupported(),
        reports_rate_limits: facts.has(Feature::ReportsRateLimits).then_some(true),
        pasted_image_native_extensions: listed(
            facts
                .pasted_image_native_extensions
                .iter()
                .map(owned)
                .collect(),
        ),
        pasted_image_reference_template: facts.pasted_image_reference_template.map(str::to_owned),
        supports_summarize: Some(facts.has(Feature::Summarizes)),
        reports_turn_end: Some(facts.reports_turn_end),
        reports_user_messages: Some(reads_user_messages(facts)),
        supports_answer_from_context: Some(facts.has(Feature::AnswersFromContext)),
        answer_capabilities: facts.answer_capabilities.clone(),
        kangentic_mcp: facts.kangentic_mcp,
        design_model: facts.design_model.map(str::to_owned),
        design_effort: facts.design_effort.map(str::to_owned),
        supports_workflow_agent: Some(can_be_workflow_agent(workflow_agent_facts(facts))),
        supports_plan_auto_approval: Some(facts.has(Feature::SupportsPlanAutoApproval)),
        publishes_artifacts: Some(facts.has(Feature::ArtifactPublishing)),
        capabilities: None,
        remote_execution: adapter.remote_execution().map(|remote| remote.info()),
        launch_options: listed(adapter.launch_options()),
    }
}

/// `entryOf`: the adapter's facts, with what its CLI on this computer said.
pub(super) fn entry_of(
    adapter: &dyn AgentAdapter,
    info: &AgentInfo,
    read: CliRead,
) -> AgentDetectionInfo {
    let declared = declared(adapter);
    // A CLI whose modes depend on its version names them itself.
    let of_the_cli = read
        .capabilities
        .as_ref()
        .and_then(|own| own.permissions.clone());
    AgentDetectionInfo {
        permissions: of_the_cli.unwrap_or(declared.permissions),
        found: info.found,
        path: info.path.clone(),
        version: info.version.clone(),
        cli_target: info.cli_target.clone(),
        detection_error: info.detection_error.clone(),
        unsupported_target: info.unsupported_target.then_some(true),
        authenticated: read.authenticated,
        capabilities: read.capabilities,
        ..declared
    }
}

/// `nameLearnedModels`: names the models the app saw in use that an agent's own list did not name. A name of that
/// list wins. The inventory itself stays as it is, so a model seen later is named by the next call.
#[must_use]
pub fn name_learned_models(
    registry: &AgentRegistry,
    agents: &[AgentDetectionInfo],
    learned_models_by_agent: Option<&IndexMap<String, Vec<String>>>,
) -> Vec<AgentDetectionInfo> {
    let mut agents = agents.to_vec();
    for entry in &mut agents {
        let learned = learned_models_by_agent.and_then(|learned| learned.get(&entry.name));
        let (Some(learned), Some(capabilities), Some(adapter)) =
            (learned, &mut entry.capabilities, registry.get(&entry.name))
        else {
            continue;
        };
        let discovered = capabilities.model_display_names.as_ref();
        let is_named = |model: &str| {
            let name = discovered.and_then(|names| names.get(model));
            name.is_some_and(|name| !name.is_empty())
        };
        let unnamed = learned.iter().filter(|model| !is_named(model));
        let mut names: IndexMap<String, String> = unnamed
            .filter_map(|model| {
                let name = adapter.model_display_name(model)?;
                (!name.is_empty()).then(|| (model.clone(), name))
            })
            .collect();
        if !names.is_empty() {
            names.extend(capabilities.model_display_names.take().unwrap_or_default());
            capabilities.model_display_names = Some(names);
        }
    }
    agents
}
