//! The lines of the index's sources, for the Index panel and for the card of the first build:
//! `use-index-source-lines.ts`.

use kangentic_shared_content::retrieval::answer_agent::{
    AgentJob, agent_job_choice, answer_setup_gap, task_summaries_on,
};
use kangentic_shared_types::KnowledgeGraphIndexSummary;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_settings_panel::settings::settings_card::CardSource;
use kangentic_ui_settings_tabs::knowledge_graph_tab::index_sources::{
    SourceRequirementInput, source_requirements,
};

use crate::app::use_knowledge_graph_app;
use crate::panel::index_panel_lines::{IndexSourceLinesInput, index_source_lines};

/// `semantic_available` says that the map has vectors. They outlive switching the Knowledge Graph off, and then nothing
/// embeds, so it has to be on as well.
pub fn use_index_source_lines(
    index: &KnowledgeGraphIndexSummary,
    semantic_available: bool,
) -> Vec<CardSource> {
    let app = use_knowledge_graph_app();
    let (config, agents) = use_store(app.configs.store(), |state| {
        (
            state.config.knowledge_graph.clone(),
            state.agent_list.clone(),
        )
    });
    let config = config.as_ref();
    let semantic_on = semantic_available && app.computer.knowledge_graph_on(config);
    let choice = agent_job_choice(config, AgentJob::Answer);
    let can_answer = agents
        .iter()
        .filter(|agent| agent.found && agent.supports_answer_from_context == Some(true));
    let requirements = source_requirements(SourceRequirementInput {
        knowledge_graph_supported: app.computer.knowledge_graph_supported(),
        semantic_enabled: semantic_on,
        answer_capable_agents: can_answer.count(),
        agent_setup: answer_setup_gap(&agents, choice.agent, choice.model, true),
        agent_chosen: choice.agent.is_some_and(|agent| !agent.is_empty()),
    });
    index_source_lines(&IndexSourceLinesInput {
        index,
        semantic_available: semantic_on,
        summaries_on: task_summaries_on(config),
        code_on: config.and_then(|config| config.source_code) != Some(false),
        requirements: &requirements,
    })
}
