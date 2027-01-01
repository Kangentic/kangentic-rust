//! The agents that plan workflows and do background jobs: `WorkflowsTab.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::retrieval::answer_agent::automation_agent_choice;
use kangentic_shared_domain::js;
use kangentic_shared_domain::templates::TaskTemplateContext;
use kangentic_shared_domain::workflows::{
    DEFAULT_WORKFLOW_AGENT_PROMPT, workflow_agent_choice, workflow_agent_prompt_template,
};
use kangentic_shared_types::{AgentDetectionInfo, AppConfig};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{BOT, CIRCLE_CHECK, WORKFLOW};
use kangentic_ui_settings_panel::app::use_stats_accounts_app;
use kangentic_ui_settings_panel::setting_props;
use kangentic_ui_settings_panel::settings::setting_scope::{SettingScope, use_scoped_update};
use kangentic_ui_settings_panel::settings::settings_card::{CardTile, SettingsCard};
use kangentic_ui_stores::Shared;

use crate::fields::answer_agent_rows::{
    AgentRun, AnswerAgentChoice, AnswerAgentPatch, AnswerAgentRows, AnswerAgentSettings,
};
use crate::fields::prompt_setting_field::{
    PromptEditorDialog, PromptExpandButton, PromptSetting, PromptSettingSpec,
};
use crate::fields::tile::{change, glyph, ids, tile};

const PROMPT_TEST_ID: &str = "workflow-agent-prompt";

fn found_agents(
    agents: &[AgentDetectionInfo],
    is_capable: impl Fn(&AgentDetectionInfo) -> Option<bool>,
) -> Vec<AgentDetectionInfo> {
    let found = agents
        .iter()
        .filter(|agent| agent.found && is_capable(agent) == Some(true));
    found.cloned().collect()
}

#[component]
pub fn WorkflowsTab(global_config: Shared<AppConfig>) -> Element {
    let configs = use_stats_accounts_app().configs.clone();
    let update_global = use_scoped_update(SettingScope::Global);
    let agents = use_store(configs.store(), |state| state.agent_list.clone());
    let mut prompt_expanded = use_signal(|| false);
    let workflows = global_config.workflows.as_ref();
    let stored_prompt = workflows.and_then(|workflows| workflows.agent_prompt.as_ref()?.as_deref());
    let stored_prompt = workflow_agent_prompt_template(stored_prompt).to_owned();
    // The default is saved as no prompt, so that it follows a new version's.
    let save_prompt = move |next: String| {
        let is_own = !js::trim(&next).is_empty() && next != DEFAULT_WORKFLOW_AGENT_PROMPT;
        update_global.save(change("workflows.agentPrompt", is_own.then_some(next)));
    };
    let spec = PromptSettingSpec {
        default_text: DEFAULT_WORKFLOW_AGENT_PROMPT.to_owned(),
        label: t!("Workflow agent prompt"),
        discard_message: t!("Closing now will discard your edits to the workflow agent prompt."),
        icon: rsx! {
            Icon { icon: WORKFLOW, size: 16.0, class: "text-fg-muted" }
        },
        test_id: PROMPT_TEST_ID.to_owned(),
        context: Some(TaskTemplateContext::Workflow),
    };
    // A field reads the stored prompt once, so another one is another field.
    let prompt = rsx! {
        for stored in [stored_prompt.clone()] {
            PromptSetting {
                key: "{stored}",
                spec: spec.clone(),
                stored: stored.clone(),
                onsave: save_prompt,
            }
        }
    };
    rsx! {
        div { class: "flex flex-col gap-4",
            {tile!(SettingsCard, "workflows.agentCard", {
                icon: glyph(BOT),
                search_ids: ids(["workflows.agent", "workflows.model", "workflows.effort"]),
                test_id: "settings-card-workflow-agent",
                AnswerAgentRows {
                    choice: AnswerAgentChoice::from(workflow_agent_choice(workflows)),
                    capability: AgentRun::Interactive,
                    capable_agents: found_agents(&agents, |agent| agent.supports_workflow_agent),
                    onchange: move |patch: AnswerAgentPatch| update_global.save(change("workflows", patch)),
                    settings: AnswerAgentSettings {
                        agent: setting_props!("workflows.agent"),
                        model: setting_props!("workflows.model"),
                        effort: setting_props!("workflows.effort"),
                    },
                    test_id_prefix: "workflow-agent-setting",
                }
            })}
            {tile!(SettingsCard, "workflows.agentPrompt", {
                icon: glyph(WORKFLOW),
                test_id: "settings-card-workflow-agent-prompt",
                header_action: rsx! {
                    PromptExpandButton { test_id: PROMPT_TEST_ID, onclick: move |()| prompt_expanded.set(true) }
                },
                CardTile { {prompt} }
            })}
            {tile!(SettingsCard, "automation.agentCard", {
                icon: glyph(CIRCLE_CHECK),
                search_ids: ids(["automation.agent", "automation.model", "automation.effort"]),
                test_id: "settings-card-automation-agent",
                AnswerAgentRows {
                    choice: AnswerAgentChoice::from(automation_agent_choice(global_config.automation.as_ref())),
                    capable_agents: found_agents(&agents, |agent| agent.supports_answer_from_context),
                    onchange: move |patch: AnswerAgentPatch| update_global.save(change("automation", patch)),
                    settings: AnswerAgentSettings {
                        agent: setting_props!("automation.agent"),
                        model: setting_props!("automation.model"),
                        effort: setting_props!("automation.effort"),
                    },
                    test_id_prefix: "automation-agent",
                }
            })}
            if prompt_expanded() {
                PromptEditorDialog {
                    spec,
                    initial: stored_prompt,
                    onsave: save_prompt,
                    onclose: move |()| prompt_expanded.set(false),
                }
            }
        }
    }
}
