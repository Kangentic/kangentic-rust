//! Which agent does a job, with its model and its effort: `answer-agent-rows.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::retrieval::answer_agent::AgentJobChoice;
use kangentic_shared_domain::agent::effort_levels_for_model;
use kangentic_shared_domain::workflows::WorkflowAgentChoice;
use kangentic_shared_types::AgentDetectionInfo;
use kangentic_ui_dialogs::combobox::{Combobox, ComboboxOption};
use kangentic_ui_dialogs::model_combobox::{ModelCombobox, PlaceholderVariant};
use kangentic_ui_hooks::agents::use_agent_capability_resolution::use_agent_capability_resolution;
use kangentic_ui_hooks::agents::use_known_models::{
    use_model_aliases, use_model_context_windows, use_model_display_names,
};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_settings_panel::app::use_stats_accounts_app;
use kangentic_ui_settings_panel::settings::settings_card::CardRow;
use kangentic_ui_settings_panel::settings::settings_registry::SettingProps;
use kangentic_ui_utils_board::format::format_tokens::model_row_label;
use serde::Serialize;

/// A change of the choice. What is not named stays, and an inner `None` takes the choice away.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct AnswerAgentPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<Option<String>>,
}

/// What the settings name for a job.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnswerAgentChoice {
    pub agent: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

impl From<AgentJobChoice<'_>> for AnswerAgentChoice {
    fn from(choice: AgentJobChoice<'_>) -> Self {
        let owned = |part: Option<&str>| part.map(str::to_owned);
        Self {
            agent: owned(choice.agent),
            model: owned(choice.model),
            effort: owned(choice.effort),
        }
    }
}

impl From<WorkflowAgentChoice> for AnswerAgentChoice {
    fn from(choice: WorkflowAgentChoice) -> Self {
        Self {
            agent: choice.agent,
            model: choice.model,
            effort: choice.effort,
        }
    }
}

/// How the agent runs for the job, which decides whether it takes a model and an effort.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AgentRun {
    /// Once, without a terminal.
    #[default]
    Answer,
    /// In a terminal, as for a task.
    Interactive,
}

/// The texts of the three rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnswerAgentSettings {
    pub agent: SettingProps,
    pub model: SettingProps,
    pub effort: SettingProps,
}

/// A choice from a field, where an empty one is none.
fn chosen(next: String) -> Option<String> {
    Some(next).filter(|next| !next.is_empty())
}

#[component]
pub fn AnswerAgentRows(
    choice: AnswerAgentChoice,
    #[props(default)] capability: AgentRun,
    capable_agents: Vec<AgentDetectionInfo>,
    onchange: EventHandler<AnswerAgentPatch>,
    settings: AnswerAgentSettings,
    test_id_prefix: &'static str,
    /// What the agent's field says with nothing chosen. With it, the choice can be taken away.
    unset_label: Option<String>,
    default_model: Option<String>,
    default_effort: Option<String>,
) -> Element {
    let app = use_stats_accounts_app();
    let config = app.configs.store();
    let of_choice = |agent: &&AgentDetectionInfo| Some(&agent.name) == choice.agent.as_ref();
    let agent = capable_agents.iter().find(of_choice);
    let agent_name = agent.map(|agent| agent.name.as_str());
    let choice_unread =
        !use_store(config, |state| state.agent_list_loaded) && choice.agent.is_some();
    let resolution = use_agent_capability_resolution(config, agent_name, None);
    let capabilities = resolution
        .info
        .as_ref()
        .and_then(|info| info.capabilities.as_ref());
    let effort_levels = effort_levels_for_model(capabilities, choice.model.as_deref());
    let context_windows = use_model_context_windows(config, agent_name);
    let display_names = use_model_display_names(config, agent_name);
    let model_aliases = use_model_aliases(config, agent_name);
    let is_interactive = capability == AgentRun::Interactive;
    let answers = agent.and_then(|agent| agent.answer_capabilities.as_ref());
    let takes_model = agent.is_some()
        && if is_interactive {
            resolution.supports_model_override
        } else {
            answers.is_some_and(|answers| answers.model)
        };
    let takes_effort = agent.is_some()
        && (is_interactive || answers.is_some_and(|answers| answers.effort))
        && !effort_levels.is_empty();
    let recommended_effort = if is_interactive {
        default_effort
    } else {
        answers.and_then(|answers| answers.default_effort.clone())
    };
    let effort_default =
        recommended_effort.filter(|effort| !effort.is_empty() && effort_levels.contains(effort));
    let model_default = default_model
        .filter(|model| !model.is_empty())
        .map(|model| model_row_label(&model, &display_names));
    // A default that is known stands in the field as a value does.
    let look_of = |default: &Option<String>| match default {
        Some(_) => PlaceholderVariant::Resolved,
        None => PlaceholderVariant::Muted,
    };
    let can_clear = unset_label.is_some();
    let agent_placeholder = if choice_unread {
        t!("Checking...")
    } else {
        unset_label.unwrap_or_else(|| t!("Choose an agent"))
    };
    let (model_look, effort_look) = (look_of(&model_default), look_of(&effort_default));
    let model_placeholder = model_default.unwrap_or_else(|| {
        if can_clear {
            t!("Agent default")
        } else {
            t!("Choose a model")
        }
    });
    let agents = capable_agents.iter();
    let agents: Vec<_> = agents
        .map(|agent| ComboboxOption::new(&agent.name, &agent.display_name))
        .collect();
    let levels = effort_levels.iter();
    let levels: Vec<_> = levels
        .map(|level| ComboboxOption::new(level, level))
        .collect();
    let configs = app.configs.clone();
    rsx! {
        CardRow {
            search_id: settings.agent.search_id,
            label: settings.agent.label,
            description: settings.agent.description,
            Combobox {
                value: agent_name.unwrap_or_default(),
                onchange: move |next| {
                    onchange.call(AnswerAgentPatch {
                        agent: Some(chosen(next)),
                        model: Some(None),
                        effort: Some(None),
                    });
                },
                options: agents,
                placeholder: agent_placeholder,
                placeholder_variant: PlaceholderVariant::Muted,
                allow_clear: can_clear,
                test_id: "{test_id_prefix}-agent",
            }
        }
        if takes_model {
            CardRow {
                search_id: settings.model.search_id,
                label: settings.model.label,
                description: settings.model.description,
                ModelCombobox {
                    value: choice.model.unwrap_or_default(),
                    onchange: move |next| {
                        onchange.call(AnswerAgentPatch {
                            model: Some(chosen(next)),
                            ..AnswerAgentPatch::default()
                        });
                    },
                    available_models: resolution.models.clone(),
                    placeholder: model_placeholder,
                    placeholder_variant: model_look,
                    test_id: "{test_id_prefix}-model",
                    onopen: move |()| configs.rescan_models(),
                    context_windows,
                    model_display_names: display_names,
                    model_aliases,
                }
            }
        }
        if takes_effort {
            CardRow {
                search_id: settings.effort.search_id,
                label: settings.effort.label,
                description: settings.effort.description,
                Combobox {
                    value: choice.effort.unwrap_or_default(),
                    onchange: move |next| {
                        onchange.call(AnswerAgentPatch {
                            effort: Some(chosen(next)),
                            ..AnswerAgentPatch::default()
                        });
                    },
                    options: levels,
                    placeholder: effort_default.unwrap_or_else(|| t!("Agent default")),
                    placeholder_variant: effort_look,
                    test_id: "{test_id_prefix}-effort",
                }
            }
        }
    }
}
