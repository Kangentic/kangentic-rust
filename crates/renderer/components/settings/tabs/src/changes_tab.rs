//! How the Changes panel shows files and their differences: `ChangesTab.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{
    AppConfig, AppConfigDiffFileSort, AppConfigDiffViewMode, GitDiffScope, OrUnknown,
};
use kangentic_ui_kit::icon::{FILE_DIFF, LIST_TREE};
use kangentic_ui_settings_panel::settings::setting_scope::{SettingScope, use_scoped_update};
use kangentic_ui_settings_panel::settings::settings_card::{
    CardChoiceRow, CardToggleRow, SettingsCard,
};
use kangentic_ui_stores::Shared;

use crate::app::use_settings_tabs_app;
use crate::fields::tile::{choice, glyph, ids, saves, tile};

#[component]
pub fn ChangesTab(global_config: Shared<AppConfig>) -> Element {
    let app = use_settings_tabs_app();
    let update_global = use_scoped_update(SettingScope::Global);
    rsx! {
        div { class: "space-y-4",
            SettingsCard {
                icon: glyph(FILE_DIFF),
                label: t!("Diff view"),
                description: t!("How the Changes panel shows a file's diff."),
                search_ids: ids([
                    "diffViewMode",
                    "diffDefaultScope",
                    "diffIgnoreWhitespace",
                    "diffCollapseUnchanged",
                    "diffWrapLines",
                    "diffUseInlineWhenNarrow",
                ]),
                {tile!(CardChoiceRow, "diffViewMode", {
                    options: vec![
                        choice(AppConfigDiffViewMode::Split, t!("Side by side"), None),
                        choice(AppConfigDiffViewMode::Inline, t!("Inline", context: "diff view mode"), None),
                    ],
                    value: global_config.diff_view_mode.clone(),
                    onchange: saves(update_global, "diffViewMode"),
                    test_id: "diff-view-mode-choice",
                })}
                {tile!(CardChoiceRow, "diffDefaultScope", {
                    options: vec![
                        choice(GitDiffScope::Working, t!("Working", context: "diff scope"), None),
                        choice(GitDiffScope::Branch, t!("Branch", context: "diff scope"), None),
                    ],
                    value: OrUnknown::Known(app.open.to_live_scope(&global_config.diff_default_scope)),
                    onchange: saves(update_global, "diffDefaultScope"),
                    test_id: "diff-default-scope-choice",
                })}
                {tile!(CardToggleRow, "diffIgnoreWhitespace", {
                    checked: global_config.diff_ignore_whitespace,
                    onchange: saves(update_global, "diffIgnoreWhitespace"),
                })}
                {tile!(CardToggleRow, "diffCollapseUnchanged", {
                    checked: global_config.diff_collapse_unchanged,
                    onchange: saves(update_global, "diffCollapseUnchanged"),
                })}
                {tile!(CardToggleRow, "diffWrapLines", {
                    checked: global_config.diff_wrap_lines,
                    onchange: saves(update_global, "diffWrapLines"),
                })}
                {tile!(CardToggleRow, "diffUseInlineWhenNarrow", {
                    checked: global_config.diff_use_inline_when_narrow,
                    onchange: saves(update_global, "diffUseInlineWhenNarrow"),
                })}
            }
            SettingsCard {
                icon: glyph(LIST_TREE),
                label: t!("File list"),
                description: t!("How the changed files are sorted and grouped."),
                search_ids: ids(["diffFileSort", "diffFlatList"]),
                {tile!(CardChoiceRow, "diffFileSort", {
                    options: vec![
                        choice(AppConfigDiffFileSort::Name, t!("Name", context: "sort files by"), None),
                        choice(AppConfigDiffFileSort::Status, t!("Status", context: "sort files by"), None),
                        choice(AppConfigDiffFileSort::Size, t!("Size", context: "sort files by"), None),
                        choice(AppConfigDiffFileSort::Ext, t!("Extension", context: "sort files by"), None),
                    ],
                    value: global_config.diff_file_sort.clone(),
                    onchange: saves(update_global, "diffFileSort"),
                    test_id: "diff-file-sort-choice",
                })}
                {tile!(CardToggleRow, "diffFlatList", {
                    checked: global_config.diff_flat_list,
                    onchange: saves(update_global, "diffFlatList"),
                })}
            }
        }
    }
}
