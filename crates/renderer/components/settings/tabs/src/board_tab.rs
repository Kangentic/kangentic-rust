//! The columns and the panels around the board: `BoardTab.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{AppConfig, ColumnWidth};
use kangentic_ui_kit::icon::{REFRESH_CW, SQUARE_KANBAN};
use kangentic_ui_settings_panel::settings::setting_scope::{SettingScope, use_scoped_update};
use kangentic_ui_settings_panel::settings::settings_card::{
    CardChoiceRow, CardToggleRow, SettingsCard,
};
use kangentic_ui_stores::Shared;

use crate::fields::tile::{choice, glyph, ids, saves, tile};

#[component]
pub fn BoardTab(global_config: Shared<AppConfig>) -> Element {
    let update_global = use_scoped_update(SettingScope::Global);
    rsx! {
        div { class: "space-y-4",
            SettingsCard {
                icon: glyph(SQUARE_KANBAN),
                label: t!("Board layout"),
                description: t!("Column width and which panels show around the board."),
                search_ids: ids(["columnWidth", "shrinkEmptyColumns", "terminalPanelVisible", "statusBarVisible"]),
                {tile!(CardChoiceRow, "columnWidth", {
                    options: vec![
                        choice(ColumnWidth::Narrow, t!("Narrow", context: "column width"), None),
                        choice(ColumnWidth::Default, t!("Default", context: "column width"), None),
                        choice(ColumnWidth::Wide, t!("Wide", context: "column width"), None),
                        choice(ColumnWidth::Fill, t!("Fill", context: "column width"), None),
                    ],
                    value: global_config.column_width.clone(),
                    onchange: saves(update_global, "columnWidth"),
                    test_id: "column-width-choice",
                })}
                {tile!(CardToggleRow, "shrinkEmptyColumns", {
                    checked: global_config.shrink_empty_columns,
                    onchange: saves(update_global, "shrinkEmptyColumns"),
                })}
                {tile!(CardToggleRow, "terminalPanelVisible", {
                    checked: global_config.terminal_panel_visible,
                    onchange: saves(update_global, "terminalPanelVisible"),
                })}
                {tile!(CardToggleRow, "statusBarVisible", {
                    checked: global_config.status_bar_visible,
                    onchange: saves(update_global, "statusBarVisible"),
                })}
            }
            SettingsCard {
                icon: glyph(REFRESH_CW),
                label: t!("kangentic.json"),
                description: t!("The board your team shares: columns, automations and shortcuts."),
                search_ids: ids(["skipBoardConfigConfirm"]),
                {tile!(CardToggleRow, "skipBoardConfigConfirm", {
                    checked: global_config.skip_board_config_confirm,
                    onchange: saves(update_global, "skipBoardConfigConfirm"),
                })}
            }
        }
    }
}
