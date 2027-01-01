//! The startup switches an agent's CLI has: `agent-launch-option-fields.tsx`.

use dioxus::prelude::*;
use kangentic_shared_types::{AgentDetectionInfo, AppConfig};
use kangentic_ui_settings_panel::setting_props;
use kangentic_ui_settings_panel::settings::setting_scope::{SettingScope, use_scoped_update};
use kangentic_ui_settings_panel::settings::settings_card::CardToggleRow;
use kangentic_ui_stores::Shared;

use crate::fields::tile::change;

/// Nothing for an agent without any.
#[component]
pub fn AgentLaunchOptionFields(
    agent: AgentDetectionInfo,
    global_config: Shared<AppConfig>,
) -> Element {
    let update_global = use_scoped_update(SettingScope::Global);
    let setting = setting_props!("agent.launchOptions");
    let all = &global_config.agent.launch_options;
    let stored = all.get(&agent.name).cloned().unwrap_or_default();
    rsx! {
        for option in agent.launch_options.unwrap_or_default() {
            CardToggleRow {
                key: "{option.id}",
                search_id: setting.search_id,
                label: option.label,
                description: option.description,
                checked: stored.get(&option.id).copied().unwrap_or(option.default),
                onchange: {
                    let (mut all, mut stored) = (all.clone(), stored.clone());
                    let (agent, option) = (agent.name.clone(), option.id.clone());
                    move |value| {
                        stored.insert(option.clone(), value);
                        all.insert(agent.clone(), stored.clone());
                        update_global.save(change("agent.launchOptions", &all));
                    }
                },
            }
        }
    }
}
