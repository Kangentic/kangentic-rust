//! Updates, sessions, windows and links: `BehaviorTab.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{AppConfig, LinkClickTarget, OrUnknown, WindowLightDismiss};
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_kit::icon::{APP_WINDOW, BOT, CLOUD_DOWNLOAD, LINK_HORIZONTAL};
use kangentic_ui_settings_panel::settings::setting_scope::{SettingScope, use_scoped_update};
use kangentic_ui_settings_panel::settings::settings_card::{
    CardChoiceRow, CardToggleRow, SettingsCard,
};
use kangentic_ui_stores::Shared;

use crate::fields::tile::{choice, glyph, ids, saves, tile};

#[component]
pub fn BehaviorTab(global_config: Shared<AppConfig>) -> Element {
    let is_mac = use_outside().is_mac();
    let update_global = use_scoped_update(SettingScope::Global);
    let link_target = global_config.link_click_target.clone();
    rsx! {
        div { class: "space-y-4",
            {tile!(SettingsCard, "autoUpdate", {
                icon: glyph(CLOUD_DOWNLOAD),
                checked: global_config.auto_update,
                onchange: saves(update_global, "autoUpdate"),
            })}
            SettingsCard {
                icon: glyph(BOT),
                label: t!("Sessions"),
                description: t!("What happens to sessions when idle, on restart and when done."),
                search_ids: ids(["autoFocusIdleSession", "agent.autoResumeSessionsOnRestart", "stopLeftoverProcesses"]),
                {tile!(CardToggleRow, "autoFocusIdleSession", {
                    checked: global_config.auto_focus_idle_session,
                    onchange: saves(update_global, "autoFocusIdleSession"),
                })}
                {tile!(CardToggleRow, "agent.autoResumeSessionsOnRestart", {
                    checked: global_config.agent.auto_resume_sessions_on_restart,
                    onchange: saves(update_global, "agent.autoResumeSessionsOnRestart"),
                })}
                {tile!(CardToggleRow, "stopLeftoverProcesses", {
                    checked: global_config.stop_leftover_processes,
                    onchange: saves(update_global, "stopLeftoverProcesses"),
                })}
            }
            SettingsCard {
                icon: glyph(APP_WINDOW),
                label: t!("Windows", context: "task windows"),
                description: t!("How task windows close and where they reopen."),
                search_ids: ids(["windowLightDismiss", "restoreWindowPosition"]),
                {tile!(CardChoiceRow, "windowLightDismiss", {
                    options: vec![
                        choice(
                            WindowLightDismiss::Off,
                            t!("Off", context: "close on outside click"),
                            Some(t!("Clicking outside never closes a task window")),
                        ),
                        choice(
                            WindowLightDismiss::Single,
                            t!("Single", context: "close on outside click"),
                            Some(t!("Closes a task window only when it is the only one open")),
                        ),
                        choice(
                            WindowLightDismiss::Focused,
                            t!("Focused", context: "close on outside click"),
                            Some(t!("Closes the focused task window")),
                        ),
                        choice(
                            WindowLightDismiss::All,
                            t!("All", context: "close on outside click"),
                            Some(t!("Closes every open task window")),
                        ),
                    ],
                    value: global_config.window_light_dismiss.clone(),
                    onchange: saves(update_global, "windowLightDismiss"),
                    test_id: "window-light-dismiss-choice",
                })}
                {tile!(CardToggleRow, "restoreWindowPosition", {
                    checked: global_config.restore_window_position,
                    onchange: saves(update_global, "restoreWindowPosition"),
                })}
            }
            SettingsCard {
                icon: glyph(LINK_HORIZONTAL),
                label: t!("Links", context: "settings card"),
                description: if is_mac {
                    t!("Which browser a click opens, with Cmd+Click for the other.")
                } else {
                    t!("Which browser a click opens, with Ctrl+Click for the other.")
                },
                search_ids: ids(["linkClickTarget"]),
                {tile!(CardChoiceRow, "linkClickTarget", {
                    options: vec![
                        choice(
                            LinkClickTarget::Default,
                            t!("Default browser", context: "click opens links in"),
                            Some(t!("Your system's default browser")),
                        ),
                        choice(
                            LinkClickTarget::Kangentic,
                            t!("Kangentic browser", context: "click opens links in"),
                            Some(t!("The browser beside the task's terminal")),
                        ),
                    ],
                    value: link_target.unwrap_or(OrUnknown::Known(LinkClickTarget::Default)),
                    onchange: saves(update_global, "linkClickTarget"),
                    test_id: "link-click-target-choice",
                })}
            }
        }
    }
}
