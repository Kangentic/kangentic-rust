//! `src/shared/retrieval/answer-agent.ts`: which agent answers from the index, writes the summaries and does
//! the background jobs, and what Settings still misses for it.

use kangentic_shared_types::{
    AgentDetectionInfo, AnswerCapabilities, AnswerSetupGap, AppConfigAutomation,
    AppConfigKnowledgeGraph,
};
use serde::Serialize;

use crate::js::filled;
use kangentic_shared_types::text_enum;

text_enum! {
    /// What the Knowledge Graph's agent is asked to do.
    pub enum AgentJob {
        Answer = "answer",
        Summary = "summary",
    }
}

/// What Settings names for a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct AgentJobChoice<'config> {
    pub agent: Option<&'config str>,
    pub model: Option<&'config str>,
    pub effort: Option<&'config str>,
}

/// A summary always runs at the effort Kangentic recommends, so its choice names none.
#[must_use]
pub fn agent_job_choice(
    config: Option<&AppConfigKnowledgeGraph>,
    job: AgentJob,
) -> AgentJobChoice<'_> {
    config.map_or_else(AgentJobChoice::default, |config| AgentJobChoice {
        agent: chosen(&config.agent),
        model: chosen(&config.model),
        effort: match job {
            AgentJob::Answer => chosen(&config.effort),
            AgentJob::Summary => None,
        },
    })
}

#[must_use]
pub fn automation_agent_choice(config: Option<&AppConfigAutomation>) -> AgentJobChoice<'_> {
    config.map_or_else(AgentJobChoice::default, |config| AgentJobChoice {
        agent: chosen(&config.agent),
        model: chosen(&config.model),
        effort: chosen(&config.effort),
    })
}

/// A setting that is missing, `null` or a text.
fn chosen(setting: &Option<Option<String>>) -> Option<&str> {
    setting.as_ref()?.as_deref()
}

/// An agent as these rules see it.
pub trait AnswerAgentCandidate {
    fn name(&self) -> &str;
    /// Whether its CLI was found on the computer.
    fn is_found(&self) -> bool;
    fn supports_answer_from_context(&self) -> bool;
    fn answer_capabilities(&self) -> Option<&AnswerCapabilities>;
    /// Whether it can write a title.
    fn supports_summarize(&self) -> bool;
}

impl AnswerAgentCandidate for AgentDetectionInfo {
    fn name(&self) -> &str {
        &self.name
    }

    fn is_found(&self) -> bool {
        self.found
    }

    fn supports_answer_from_context(&self) -> bool {
        self.supports_answer_from_context == Some(true)
    }

    fn answer_capabilities(&self) -> Option<&AnswerCapabilities> {
        self.answer_capabilities.as_ref()
    }

    fn supports_summarize(&self) -> bool {
        self.supports_summarize == Some(true)
    }
}

/// Whether the agent Settings names for automations can run.
#[must_use]
pub fn automation_agent_ready<Agent: AnswerAgentCandidate>(
    agents: &[Agent],
    config: Option<&AppConfigAutomation>,
    require_found: bool,
) -> bool {
    let choice = automation_agent_choice(config);
    answer_setup_gap(agents, choice.agent, choice.model, require_found).is_none()
}

/// Whether that agent can also write a title.
#[must_use]
pub fn naming_agent_ready<Agent: AnswerAgentCandidate>(
    agents: &[Agent],
    config: Option<&AppConfigAutomation>,
    require_found: bool,
) -> bool {
    let named = automation_agent_choice(config).agent;
    automation_agent_ready(agents, config, require_found)
        && agents
            .iter()
            .find(|agent| Some(agent.name()) == named)
            .is_some_and(AnswerAgentCandidate::supports_summarize)
}

/// Whether finished tasks get a summary. They do unless it is switched off.
#[must_use]
pub fn task_summaries_on(config: Option<&AppConfigKnowledgeGraph>) -> bool {
    config.and_then(|config| config.task_summaries) != Some(false)
}

/// Whether the source code is indexed: unless it is switched off, once the Knowledge Graph is on and has an
/// agent.
#[must_use]
pub fn code_index_on(config: Option<&AppConfigKnowledgeGraph>) -> bool {
    config.is_some_and(|config| {
        config.source_code != Some(false)
            && config.indexing_enabled != Some(false)
            && config.enabled == Some(true)
            && filled(chosen(&config.agent)).is_some()
    })
}

text_enum! {
    /// What to do with the index of the source code.
    pub enum CodeSweepPlan {
        Index = "index",
        Clear = "clear",
        Keep = "keep",
    }
}

/// `config` is what reading the settings gave. When that fails, the index stays.
#[must_use]
pub fn code_sweep_plan<Unreadable>(
    config: Result<Option<&AppConfigKnowledgeGraph>, Unreadable>,
) -> CodeSweepPlan {
    let Ok(config) = config else {
        return CodeSweepPlan::Keep;
    };
    if code_index_on(config) {
        CodeSweepPlan::Index
    } else if config.and_then(|config| config.source_code) == Some(false) {
        CodeSweepPlan::Clear
    } else {
        CodeSweepPlan::Keep
    }
}

/// The agent Settings names, when it can answer. No other agent ever takes its place.
#[must_use]
pub fn resolve_answer_agent<'agents, Agent: AnswerAgentCandidate>(
    agents: &'agents [Agent],
    configured: Option<&str>,
    require_found: bool,
) -> Option<&'agents Agent> {
    let configured = filled(configured)?;
    agents
        .iter()
        .find(|agent| agent.name() == configured)
        .filter(|agent| {
            agent.supports_answer_from_context() && (!require_found || agent.is_found())
        })
}

/// What the user still has to choose, or `None` when the agent can run.
#[must_use]
pub fn answer_setup_gap<Agent: AnswerAgentCandidate>(
    agents: &[Agent],
    configured: Option<&str>,
    configured_model: Option<&str>,
    require_found: bool,
) -> Option<AnswerSetupGap> {
    let Some(agent) = resolve_answer_agent(agents, configured, require_found) else {
        return Some(AnswerSetupGap::Agent);
    };
    let takes_model = agent
        .answer_capabilities()
        .is_some_and(|capabilities| capabilities.model);
    (takes_model && filled(configured_model).is_none()).then_some(AnswerSetupGap::Model)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use serde::Deserialize;

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", default)]
    #[derive(Default)]
    struct Candidate {
        name: String,
        found: bool,
        supports_answer_from_context: bool,
        answer_capabilities: Option<AnswerCapabilities>,
        supports_summarize: bool,
    }

    impl AnswerAgentCandidate for Candidate {
        fn name(&self) -> &str {
            &self.name
        }

        fn is_found(&self) -> bool {
            self.found
        }

        fn supports_answer_from_context(&self) -> bool {
            self.supports_answer_from_context
        }

        fn answer_capabilities(&self) -> Option<&AnswerCapabilities> {
            self.answer_capabilities.as_ref()
        }

        fn supports_summarize(&self) -> bool {
            self.supports_summarize
        }
    }

    #[test]
    fn reads_the_knowledge_graphs_settings() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "knowledge-graph-settings") {
            let config: Option<AppConfigKnowledgeGraph> = case.argument(0);
            let config = config.as_ref();
            case.assert_returns(&(
                agent_job_choice(config, AgentJob::Answer),
                agent_job_choice(config, AgentJob::Summary),
                task_summaries_on(config),
                code_index_on(config),
                code_sweep_plan::<()>(Ok(config)),
            ));
        }
        for case in load(env!("CARGO_MANIFEST_DIR"), "code-sweep-plan-unreadable") {
            case.assert_returns(&code_sweep_plan(Err("unreadable")));
        }
    }

    #[test]
    fn finds_what_the_setup_misses() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "answer-setup") {
            let agents: Vec<Candidate> = case.argument(0);
            let config: Option<AppConfigAutomation> = case.argument(1);
            let require_found: bool = case.argument(2);
            let choice = automation_agent_choice(config.as_ref());
            let resolved = resolve_answer_agent(&agents, choice.agent, require_found);
            case.assert_returns(&(
                choice,
                resolved.map(AnswerAgentCandidate::name),
                answer_setup_gap(&agents, choice.agent, choice.model, require_found),
                automation_agent_ready(&agents, config.as_ref(), require_found),
                naming_agent_ready(&agents, config.as_ref(), require_found),
            ));
        }
    }
}
