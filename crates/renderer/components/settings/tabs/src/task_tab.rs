//! What a card and the bar under a task's terminal show: `TaskTab.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{AppConfig, AppConfigCardDensity, AppConfigCardPreview};
use kangentic_ui_kit::icon::{PANEL_BOTTOM, SQUARE_STACK};
use kangentic_ui_settings_panel::settings::setting_scope::{SettingScope, use_scoped_update};
use kangentic_ui_settings_panel::settings::settings_card::{
    CardChoiceRow, CardToggleRow, SettingsCard,
};
use kangentic_ui_stores::Shared;

use crate::fields::tile::{choice, glyph, ids, saves, tile};

#[component]
pub fn TaskTab(global_config: Shared<AppConfig>) -> Element {
    let update_global = use_scoped_update(SettingScope::Global);
    let bar = &global_config.context_bar;
    rsx! {
        div { class: "space-y-4",
            SettingsCard {
                icon: glyph(SQUARE_STACK),
                label: t!("Cards"),
                description: t!("How much each task card shows on the board."),
                search_ids: ids([
                    "cardDensity",
                    "cardPreview",
                    "showTaskNumbers",
                    "showTaskPriority",
                    "showTaskLabels",
                    "showTaskArtifacts",
                    "showTaskIssues",
                    "showTaskPullRequests",
                ]),
                {tile!(CardChoiceRow, "cardDensity", {
                    options: vec![
                        choice(AppConfigCardDensity::Compact, t!("Compact", context: "card density"), None),
                        choice(AppConfigCardDensity::Default, t!("Default", context: "card density"), None),
                        choice(AppConfigCardDensity::Comfortable, t!("Comfortable", context: "card density"), None),
                    ],
                    value: global_config.card_density.clone(),
                    onchange: saves(update_global, "cardDensity"),
                    test_id: "card-density-choice",
                })}
                {tile!(CardChoiceRow, "cardPreview", {
                    options: vec![
                        choice(
                            AppConfigCardPreview::AgentLatestMessage,
                            t!("Latest", context: "card preview"),
                            Some(t!("The agent's newest message")),
                        ),
                        choice(
                            AppConfigCardPreview::AgentMessages,
                            t!("Recent", context: "card preview"),
                            Some(t!("The agent's recent messages, one line each")),
                        ),
                        choice(
                            AppConfigCardPreview::Description,
                            t!("Description", context: "card preview"),
                            Some(t!("The task's description")),
                        ),
                    ],
                    value: global_config.card_preview.clone(),
                    onchange: saves(update_global, "cardPreview"),
                    test_id: "card-preview-choice",
                })}
                {tile!(CardToggleRow, "showTaskNumbers", {
                    checked: global_config.show_task_numbers,
                    onchange: saves(update_global, "showTaskNumbers"),
                })}
                {tile!(CardToggleRow, "showTaskPriority", {
                    checked: global_config.show_task_priority,
                    onchange: saves(update_global, "showTaskPriority"),
                })}
                {tile!(CardToggleRow, "showTaskLabels", {
                    checked: global_config.show_task_labels,
                    onchange: saves(update_global, "showTaskLabels"),
                })}
                {tile!(CardToggleRow, "showTaskArtifacts", {
                    checked: global_config.show_task_artifacts,
                    onchange: saves(update_global, "showTaskArtifacts"),
                })}
                {tile!(CardToggleRow, "showTaskIssues", {
                    checked: global_config.show_task_issues,
                    onchange: saves(update_global, "showTaskIssues"),
                })}
                {tile!(CardToggleRow, "showTaskPullRequests", {
                    checked: global_config.show_task_pull_requests,
                    onchange: saves(update_global, "showTaskPullRequests"),
                })}
            }
            SettingsCard {
                icon: glyph(PANEL_BOTTOM),
                label: t!("Context bar"),
                description: t!("Which stats show in the bar under a task's terminal."),
                search_ids: ids([
                    "contextBar.showShell",
                    "contextBar.showVersion",
                    "contextBar.showElapsed",
                    "contextBar.showCost",
                    "contextBar.showToolCalls",
                    "contextBar.showAgentActive",
                    "contextBar.showTokens",
                    "contextBar.showContextFraction",
                    "contextBar.showProgressBar",
                    "contextBar.showRateLimits",
                ]),
                {tile!(CardToggleRow, "contextBar.showShell", {
                    checked: bar.show_shell,
                    onchange: saves(update_global, "contextBar.showShell"),
                })}
                {tile!(CardToggleRow, "contextBar.showVersion", {
                    checked: bar.show_version,
                    onchange: saves(update_global, "contextBar.showVersion"),
                })}
                {tile!(CardToggleRow, "contextBar.showElapsed", {
                    checked: bar.show_elapsed,
                    onchange: saves(update_global, "contextBar.showElapsed"),
                })}
                {tile!(CardToggleRow, "contextBar.showCost", {
                    checked: bar.show_cost,
                    onchange: saves(update_global, "contextBar.showCost"),
                })}
                {tile!(CardToggleRow, "contextBar.showToolCalls", {
                    checked: bar.show_tool_calls,
                    onchange: saves(update_global, "contextBar.showToolCalls"),
                })}
                {tile!(CardToggleRow, "contextBar.showAgentActive", {
                    checked: bar.show_agent_active,
                    onchange: saves(update_global, "contextBar.showAgentActive"),
                })}
                {tile!(CardToggleRow, "contextBar.showTokens", {
                    checked: bar.show_tokens,
                    onchange: saves(update_global, "contextBar.showTokens"),
                })}
                {tile!(CardToggleRow, "contextBar.showContextFraction", {
                    checked: bar.show_context_fraction,
                    onchange: saves(update_global, "contextBar.showContextFraction"),
                })}
                {tile!(CardToggleRow, "contextBar.showProgressBar", {
                    checked: bar.show_progress_bar,
                    onchange: saves(update_global, "contextBar.showProgressBar"),
                })}
                {tile!(CardToggleRow, "contextBar.showRateLimits", {
                    checked: bar.show_rate_limits,
                    onchange: saves(update_global, "contextBar.showRateLimits"),
                })}
            }
        }
    }
}
