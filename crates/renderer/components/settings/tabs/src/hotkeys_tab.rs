//! Every hotkey, and the combo it has: `HotkeysTab.tsx`.

use std::collections::HashSet;

use dioxus::prelude::*;
use indexmap::{IndexMap, IndexSet};
use kangentic_i18n::t;
use kangentic_shared_content::keybindings::registry::{
    ConflictSeverity, DetectConflictsOptions, KEYBINDINGS, KeyConflict, KeyGroup,
    KeybindingDefinition, detect_conflicts, effective_combo,
};
use kangentic_shared_types::{AppConfig, KeybindingsProbeGlobalResultValue};
use kangentic_ui_common::asking::{Show as _, ask, go_on};
use kangentic_ui_common::badges::count_badge::{CountBadge, CountBadgeSize, CountBadgeVariant};
use kangentic_ui_common::badges::pill::{Pill, PillSize, Trans};
use kangentic_ui_common::dialogs::confirm_dialog::{ConfirmDialog, ConfirmVariant};
use kangentic_ui_common::layout::pieces::use_in_pieces;
use kangentic_ui_common::overlays::tooltip::Tooltip;
use kangentic_ui_kit::icon::{
    APP_WINDOW, BUG, FILE_DIFF, GLOBE, KEYBOARD, MIC, PANEL_TOP, ROTATE_CCW, SQUARE_TERMINAL,
};
use kangentic_ui_kit::{Icon, IconData, use_core};
use kangentic_ui_settings_panel::settings::keybindings::hotkey_row::HotkeyRow;
use kangentic_ui_settings_panel::settings::keybindings::key_capture_input::SaveCombo;
use kangentic_ui_settings_panel::settings::keybindings::os_hotkey_banner::OsHotkeyBanner;
use kangentic_ui_settings_panel::settings::setting_scope::{SettingScope, use_scoped_update};
use kangentic_ui_settings_panel::settings::settings_card::SettingsCard;
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::screen::{Life, use_effect_on};
use kangentic_ui_utils_board::input::keybindings::is_mac_platform;
use kangentic_window_api::messages::keybindings::ProbeGlobal;

use crate::app::use_settings_tabs_app;
use crate::fields::tile::{change, glyph, ids};

fn group_card(group: KeyGroup) -> (String, String, IconData) {
    match group {
        KeyGroup::General => (
            t!("General"),
            t!("Hotkeys that work anywhere in the app."),
            KEYBOARD,
        ),
        KeyGroup::Dictation => (
            t!("Dictation"),
            t!("Push-to-talk and the other dictation keys."),
            MIC,
        ),
        KeyGroup::TaskDetail => (
            t!("Task detail"),
            t!("Keys for an open task window."),
            PANEL_TOP,
        ),
        KeyGroup::GitChanges => (
            t!("Git changes"),
            t!("Keys for the Changes panel and its diff."),
            FILE_DIFF,
        ),
        KeyGroup::Windows => (
            t!("Windows", context: "task windows"),
            t!("Moving between task windows and arranging them."),
            APP_WINDOW,
        ),
        KeyGroup::Browser => (t!("Browser"), t!("Keys for the Kangentic browser."), GLOBE),
        KeyGroup::Terminal => (
            t!("Terminal"),
            t!("Copy, paste, interrupt and open links in a terminal."),
            SQUARE_TERMINAL,
        ),
        KeyGroup::Developer => (
            t!("Developer"),
            t!("Debug tools in development builds."),
            BUG,
        ),
    }
}

/// The hotkeys in a conflict of this kind.
fn ids_with(conflicts: &[KeyConflict], severity: ConflictSeverity) -> HashSet<&'static str> {
    let conflicts = conflicts
        .iter()
        .filter(|conflict| conflict.severity == severity);
    conflicts
        .flat_map(|conflict| conflict.ids.iter().copied())
        .collect()
}

#[component]
pub fn HotkeysTab(global_config: Shared<AppConfig>) -> Element {
    let core = use_core();
    let tabs = use_settings_tabs_app();
    let update_global = use_scoped_update(SettingScope::Global);
    let overrides = global_config.hotkey_overrides.clone();
    let is_dev = tabs.is_dev;
    let mut show_reset_all = use_signal(|| false);
    let probe_status = use_signal(IndexMap::<String, KeybindingsProbeGlobalResultValue>::new);
    let visible = KEYBINDINGS
        .iter()
        .filter(move |definition| !definition.hidden && (!definition.dev_only || is_dev));
    let options = DetectConflictsOptions {
        include_dev_only: is_dev,
        mod_is_ctrl: !is_mac_platform(&tabs.computer.platform),
    };
    let conflicts = detect_conflicts(Some(&overrides), options);
    let conflict_ids = ids_with(&conflicts, ConflictSeverity::Conflict);
    let terminal_warn_ids = ids_with(&conflicts, ConflictSeverity::TerminalWarn);
    let combos_in_conflict: HashSet<&str> = conflicts
        .iter()
        .filter(|conflict| conflict.severity == ConflictSeverity::Conflict)
        .map(|conflict| conflict.combo.as_str())
        .collect();
    let conflict_combo_count = combos_in_conflict.len();
    let custom_count = KEYBINDINGS
        .iter()
        .filter(|definition| overrides.contains_key(definition.id))
        .count();

    // As in the original it asks again whenever the settings were read again, which is after any of them was saved.
    use_effect_on(global_config.clone(), {
        let visible = visible.clone();
        move |global_config| {
            let overrides = &global_config.hotkey_overrides;
            let combos: IndexSet<&str> = visible
                .filter(|definition| definition.rebindable)
                .map(|definition| effective_combo(definition.id, Some(overrides)))
                .filter(|combo| !combo.is_empty())
                .collect();
            if combos.is_empty() {
                return None;
            }
            let combos = combos.into_iter().map(str::to_owned).collect();
            let life = Life::default();
            let ends = life.clone().end_on_drop();
            drop(go_on(async move {
                // Without an answer no combo is marked as taken.
                if let Ok(result) = ask(&core, ProbeGlobal { combos }).await
                    && !life.is_over()
                {
                    probe_status.show(result);
                }
            }));
            Some(ends)
        }
    });

    let save = move |overrides: IndexMap<String, String>| {
        update_global.save(change("hotkeyOverrides", overrides));
    };
    let row = |definition: &'static KeybindingDefinition| {
        let effective = effective_combo(definition.id, Some(&overrides));
        let taken = definition.rebindable
            && probe_status.read().get(effective)
                == Some(&KeybindingsProbeGlobalResultValue::Taken);
        let (with_combo, without) = (overrides.clone(), overrides.clone());
        rsx! {
            HotkeyRow {
                key: "{definition.id}",
                definition,
                effective,
                is_custom: overrides.contains_key(definition.id),
                conflict: conflict_ids.contains(definition.id),
                terminal_warn: terminal_warn_ids.contains(definition.id),
                taken,
                oncommit: move |combo: String| {
                    let mut overrides = with_combo.clone();
                    overrides.insert(definition.id.to_owned(), combo);
                    Box::new(move || save(overrides)) as SaveCombo
                },
                onreset: move |()| {
                    let mut overrides = without.clone();
                    overrides.shift_remove(definition.id);
                    save(overrides);
                },
            }
        }
    };
    let drawn = use_in_pieces(KeyGroup::ALL.len(), 2);
    let groups = KeyGroup::ALL.iter().take(drawn).filter_map(|group| {
        let rows: Vec<Element> = visible
            .clone()
            .filter(|definition| definition.group == *group)
            .map(row)
            .collect();
        if rows.is_empty() {
            return None;
        }
        let (label, description, icon) = group_card(*group);
        Some(rsx! {
            SettingsCard {
                key: "{group.as_str()}",
                icon: glyph(icon),
                label,
                description,
                search_ids: ids(["hotkeys"]),
                test_id: "hotkey-group-{group.as_str()}",
                {rows.into_iter()}
            }
        })
    });

    let status = (conflict_combo_count > 0).then(|| {
        rsx! {
            span {
                class: "inline-flex items-center gap-1.5 text-xs text-red-400",
                "data-testid": "hotkey-conflict-summary",
                {t!("{conflictComboCount, plural, one {Conflict detected} other {Conflicts detected}}", conflictComboCount = conflict_combo_count)}
                CountBadge {
                    count: conflict_combo_count,
                    variant: CountBadgeVariant::Tinted,
                    size: CountBadgeSize::Pill,
                    test_id: "hotkey-conflict-count",
                }
            }
        }
    });
    let action = rsx! {
        Tooltip {
            label: if custom_count == 0 { t!("Every hotkey is at its default") } else { t!("Restore every hotkey to its default") },
            draw: move |tip: Vec<Attribute>| rsx! {
                Pill {
                    size: PillSize::Md,
                    onclick: move |_| show_reset_all.set(true),
                    disabled: custom_count == 0,
                    class: "text-fg-muted bg-surface-hover/50 enabled:hover:bg-surface-hover enabled:hover:text-fg-secondary disabled:opacity-40 disabled:cursor-default transition-colors",
                    "data-testid": "hotkeys-reset-all",
                    attributes: tip,
                    Icon { icon: ROTATE_CCW, size: 14.0 }
                    " "
                    Trans { {t!("Reset to default")} }
                }
            },
        }
    };
    rsx! {
        div { class: "space-y-4", "data-testid": "hotkeys-tab",
            SettingsCard {
                icon: glyph(KEYBOARD),
                label: t!("Hotkeys"),
                description: t!("Rebind any hotkey, with conflicts and taken combos flagged."),
                search_ids: ids(["hotkeys"]),
                OsHotkeyBanner { status, action }
            }
            {groups}
            if show_reset_all() {
                ConfirmDialog {
                    title: t!("Reset all hotkeys?"),
                    variant: ConfirmVariant::Warning,
                    message: t!("This restores every hotkey to its default. Your custom bindings will be removed."),
                    confirm_label: t!("Reset all"),
                    onconfirm: move |_| {
                        save(IndexMap::new());
                        show_reset_all.set(false);
                    },
                    oncancel: move |()| show_reset_all.set(false),
                }
            }
        }
    }
}
