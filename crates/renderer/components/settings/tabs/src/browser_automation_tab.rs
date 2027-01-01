//! What an agent may do in the browser: `BrowserAutomationTab.tsx`.

use dioxus::prelude::*;
use kangentic_shared_types::AppConfig;
use kangentic_ui_kit::icon::GLOBE;
use kangentic_ui_settings_panel::settings::setting_scope::{SettingScope, use_scoped_update};
use kangentic_ui_settings_panel::settings::settings_card::{CardToggleRow, SettingsCard};
use kangentic_ui_stores::Shared;

use crate::fields::tile::{glyph, ids, saves, tile};

#[component]
pub fn BrowserAutomationTab(global_config: Shared<AppConfig>) -> Element {
    let update_global = use_scoped_update(SettingScope::Global);
    let automation = global_config.browser_automation.unwrap_or_default();
    let enabled = automation.enabled != Some(false);
    let allow_navigation = automation.allow_navigation != Some(false);
    tile!(SettingsCard, "browserAutomation.enabled", {
        icon: glyph(GLOBE),
        search_ids: ids([
            "browserAutomation.allowInteraction",
            "browserAutomation.allowNavigation",
            "browserAutomation.restrictNavigationToLocalhost",
            "browserAutomation.allowEval",
        ]),
        checked: enabled,
        onchange: saves(update_global, "browserAutomation.enabled"),
        if enabled {
            {tile!(CardToggleRow, "browserAutomation.allowInteraction", {
                inline_description: true,
                checked: automation.allow_interaction != Some(false),
                onchange: saves(update_global, "browserAutomation.allowInteraction"),
            })}
            {tile!(CardToggleRow, "browserAutomation.allowNavigation", {
                inline_description: true,
                checked: allow_navigation,
                onchange: saves(update_global, "browserAutomation.allowNavigation"),
            })}
            if allow_navigation {
                {tile!(CardToggleRow, "browserAutomation.restrictNavigationToLocalhost", {
                    inline_description: true,
                    nested: true,
                    checked: automation.restrict_navigation_to_localhost == Some(true),
                    onchange: saves(update_global, "browserAutomation.restrictNavigationToLocalhost"),
                })}
            }
            {tile!(CardToggleRow, "browserAutomation.allowEval", {
                inline_description: true,
                checked: automation.allow_eval == Some(true),
                onchange: saves(update_global, "browserAutomation.allowEval"),
            })}
        }
    })
}
