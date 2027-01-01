//! What helps to find a fault: `DeveloperTab.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::keybindings::registry::effective_combo;
use kangentic_shared_types::AppConfig;
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_kit::icon::BUG;
use kangentic_ui_settings_panel::settings::setting_scope::{SettingScope, use_scoped_update};
use kangentic_ui_settings_panel::settings::settings_card::{
    CardToggleRow, SettingTag, SettingsCard,
};
use kangentic_ui_stores::Shared;
use kangentic_ui_utils_board::input::keybindings::format_combo;

use crate::app::use_settings_tabs_app;
use crate::fields::tile::{glyph, ids, saves, tile};

#[component]
pub fn DeveloperTab(global_config: Shared<AppConfig>) -> Element {
    let app = use_settings_tabs_app();
    let is_mac = use_outside().is_mac();
    let update_global = use_scoped_update(SettingScope::Global);
    let developer = global_config.developer.unwrap_or_default();
    let overlay_combo =
        effective_combo("debug.toggleOverlay", Some(&global_config.hotkey_overrides));
    let overlay_tag = (!overlay_combo.is_empty()).then(|| {
        rsx! {
            SettingTag { {format_combo(overlay_combo, is_mac)} }
        }
    });
    rsx! {
        div { class: "space-y-4", "data-testid": "developer-tab",
            SettingsCard {
                icon: glyph(BUG),
                label: t!("Diagnostics"),
                description: t!("Debug overlays and logs for diagnosing sessions."),
                search_ids: ids([
                    "developer.activityDebugOverlay",
                    "developer.persistConsoleLogs",
                    "developer.crashReports",
                    "developer.recordIpcTraffic",
                ]),
                {tile!(CardToggleRow, "developer.activityDebugOverlay", {
                    label_trailing: overlay_tag,
                    checked: developer.activity_debug_overlay == Some(true),
                    onchange: saves(update_global, "developer.activityDebugOverlay"),
                })}
                {tile!(CardToggleRow, "developer.persistConsoleLogs", {
                    checked: developer.persist_console_logs.unwrap_or(app.is_dev),
                    onchange: saves(update_global, "developer.persistConsoleLogs"),
                })}
                {tile!(CardToggleRow, "developer.crashReports", {
                    checked: true,
                    disabled: true,
                    onchange: |_| {},
                })}
                {tile!(CardToggleRow, "developer.recordIpcTraffic", {
                    checked: developer.record_ipc_traffic.unwrap_or(app.is_dev && app.is_ephemeral_preview),
                    onchange: saves(update_global, "developer.recordIpcTraffic"),
                })}
            }
            if app.is_dev {
                {app.open.dev_tools_sections(global_config)}
            }
        }
    }
}
