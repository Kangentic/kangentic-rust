//! Which agent designs, its guide, and what stays of its work: `ArtifactsTab.tsx`.

pub mod design_guide_card;
pub mod design_guide_dialog;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::artifacts::design_agent_choice::{
    design_agent_choice, design_agent_permission,
};
use kangentic_shared_types::{
    AgentDetectionInfo, AppConfig, ArtifactsOnDone, DesignGuideEdit, OrUnknown,
};
use kangentic_ui_dialogs::combobox::{Combobox, ComboboxOption};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::icon::{BOT, HISTORY};
use kangentic_ui_settings_panel::app::use_stats_accounts_app;
use kangentic_ui_settings_panel::setting_props;
use kangentic_ui_settings_panel::settings::setting_scope::{SettingScope, use_scoped_update};
use kangentic_ui_settings_panel::settings::settings_card::{CardChoiceRow, CardRow, SettingsCard};
use kangentic_ui_stores::Shared;
use serde_json::Value;

use crate::artifacts_tab::design_guide_card::DesignGuideCard;
use crate::fields::answer_agent_rows::{
    AgentRun, AnswerAgentChoice, AnswerAgentPatch, AnswerAgentRows, AnswerAgentSettings,
};
use crate::fields::tile::{change, change_at, choice, glyph, ids, saves, tile};

#[component]
pub fn ArtifactsTab(
    global_config: Shared<AppConfig>,
    onsave_design_guide: Callback<DesignGuideEdit>,
) -> Element {
    let configs = use_stats_accounts_app().configs.clone();
    let update_global = use_scoped_update(SettingScope::Global);
    let agents = use_store(configs.store(), |state| state.agent_list.clone());
    let capable = agents
        .iter()
        .filter(|agent| agent.found && agent.kangentic_mcp.is_some());
    let capable: Vec<AgentDetectionInfo> = capable.cloned().collect();
    let artifacts = global_config.artifacts.as_ref();
    let stored = design_agent_choice(artifacts);
    let chosen = capable
        .iter()
        .find(|agent| Some(&agent.name) == stored.agent.as_ref());
    let permission_row = chosen.map(|agent| {
        let stored = stored.permission_mode.as_ref();
        let mode = design_agent_permission(stored, &agent.permissions, &agent.default_permission);
        let options = agent.permissions.iter();
        let options: Vec<_> = options
            .map(|entry| ComboboxOption::new(entry.mode.as_str(), &entry.label))
            .collect();
        tile!(CardRow, "artifacts.designPermission", {
            Combobox {
                value: mode.as_str(),
                onchange: move |next: String| {
                    update_global.save(change("artifacts.designAgent.permissionMode", next));
                },
                options,
                allow_clear: false,
                test_id: "design-agent-setting-permission",
            }
        })
    });
    let save_choice = move |patch: AnswerAgentPatch| {
        let mut saved = change("artifacts.designAgent", &patch);
        if patch.agent.is_some() {
            // The other agent has other modes.
            let none = change_at(&["permissionMode"], Value::Null).0;
            let group = saved
                .0
                .get_mut("artifacts")
                .and_then(|part| part.get_mut("designAgent"));
            if let Some(Value::Object(own)) = group {
                own.extend(none);
            }
        }
        update_global.save(saved);
    };
    let on_done = artifacts.and_then(|artifacts| artifacts.on_done.clone());
    let rows = rsx! {
        AnswerAgentRows {
            choice: AnswerAgentChoice {
                agent: stored.agent.clone(),
                model: stored.model.clone(),
                effort: stored.effort.clone(),
            },
            capability: AgentRun::Interactive,
            capable_agents: capable.clone(),
            onchange: save_choice,
            settings: AnswerAgentSettings {
                agent: setting_props!("artifacts.designAgent"),
                model: setting_props!("artifacts.designModel"),
                effort: setting_props!("artifacts.designEffort"),
            },
            test_id_prefix: "design-agent-setting",
            unset_label: t!("Task's agent"),
            default_model: chosen.and_then(|agent| agent.design_model.clone()),
            default_effort: chosen.and_then(|agent| agent.design_effort.clone()),
        }
    };
    rsx! {
        div { class: "space-y-4",
            {tile!(SettingsCard, "artifacts.designAgentCard", {
                icon: glyph(BOT),
                search_ids: ids([
                    "artifacts.designAgent",
                    "artifacts.designModel",
                    "artifacts.designEffort",
                    "artifacts.designPermission",
                ]),
                test_id: "settings-card-design-agent",
                {rows}
                {permission_row}
            })}
            DesignGuideCard { artifacts: artifacts.cloned(), onsave: onsave_design_guide }
            SettingsCard {
                icon: glyph(HISTORY),
                label: t!("Artifact versions"),
                description: t!("The original and every saved version of a task's artifacts."),
                search_ids: ids(["artifacts.onDone"]),
                {tile!(CardChoiceRow, "artifacts.onDone", {
                    options: vec![
                        choice(
                            ArtifactsOnDone::Keep,
                            t!("Keep", context: "artifacts on done"),
                            Some(t!("The task's artifacts stay after it is done")),
                        ),
                        choice(
                            ArtifactsOnDone::Delete,
                            t!("Delete", context: "artifacts on done"),
                            Some(t!("Deletes the task's artifacts when it reaches Done")),
                        ),
                    ],
                    value: on_done.unwrap_or(OrUnknown::Known(ArtifactsOnDone::Keep)),
                    onchange: saves(update_global, "artifacts.onDone"),
                    test_id: "artifacts-on-done-choice",
                })}
            }
        }
    }
}
