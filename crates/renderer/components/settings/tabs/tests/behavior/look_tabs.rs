//! The Theme, Terminal and Hotkeys tabs: `theme-swatch-grid.spec.ts`, `hotkeys-settings.spec.ts`, and the cases of
//! `settings-panel.spec.ts` about the terminal. Pointing, typing in a box for a combo and the menus are in the walks.

use std::collections::HashSet;

use kangentic_shared_types::{NAMED_THEMES, Number, ThemeMode};
use serde_json::{Value, json};

use super::config_tabs::value;
use super::driver::TabPage;
use super::{open_project, saved, saved_in_alpha, with};

const GRID: &str = "role=radiogroup";
const FOLLOW: &str = "aria-label=Follow system appearance";

fn theme(overrides: Value) -> TabPage {
    TabPage::open(
        "theme",
        with(open_project(), json!({ "overrides": overrides })),
        json!({}),
    )
}

fn tile(theme: &str) -> String {
    format!("theme-tile-{theme}")
}

fn picked(page: &TabPage) -> Vec<&'static str> {
    let ids = NAMED_THEMES.map(|theme| theme.id.as_str());
    ids.into_iter()
        .filter(|id| page.is_checked(&tile(id)))
        .collect()
}

/// The theme the app shows.
fn shown(page: &TabPage) -> String {
    page.tabs().app.configs.get().shown_theme().to_string()
}

#[test]
fn a_tile_saves_the_theme_for_the_project() {
    let mut page = theme(json!(null));
    assert_eq!(
        (picked(&page), shown(&page)),
        (vec!["dark"], "dark".to_owned())
    );
    page.click(&tile("moon"));
    assert_eq!(page.asked(), [saved_in_alpha(json!({ "theme": "moon" }))]);
    assert_eq!(
        (picked(&page), shown(&page)),
        (vec!["moon"], "moon".to_owned())
    );
    // Nothing is previewed any more once it is saved.
    assert_eq!(page.tabs().app.configs.get().theme_preview, None);
}

#[test]
fn only_the_picked_tile_is_a_stop_of_the_tab_key() {
    let page = theme(json!({ "theme": "moon" }));
    for theme in NAMED_THEMES {
        let expected = if theme.id == ThemeMode::Moon {
            "0"
        } else {
            "-1"
        };
        let tile = page.get(&tile(theme.id.as_str()));
        assert_eq!(
            tile.attribute("tabindex"),
            Some(expected),
            "{}",
            theme.label
        );
        assert_eq!(tile.attribute("aria-label"), Some(theme.label));
    }
}

#[test]
fn the_keys_move_through_the_grid() {
    // The key, and where it goes from the theme before it. `None` leaves the theme.
    let moves = [
        ("dark", "ArrowRight", Some("rust")),
        ("rust", "ArrowDown", Some("ocean")),
        ("ocean", "ArrowDown", Some("clay")),
        ("clay", "ArrowUp", Some("ocean")),
        ("ocean", "End", Some("peach")),
        ("peach", "ArrowRight", Some("dark")),
        ("dark", "ArrowUp", None),
        ("moon", "ArrowUp", None),
        ("mint", "ArrowDown", None),
        ("dark", "ArrowLeft", Some("peach")),
        ("peach", "Home", Some("dark")),
        ("dark", "m", Some("moon")),
        ("moon", "m", Some("mint")),
        ("mint", "M", Some("moon")),
        ("moon", "q", None),
        ("moon", "1", None),
        ("moon", "Enter", None),
        ("moon", "Tab", None),
    ];
    for (from, key, to) in moves {
        let mut page = theme(json!({ "theme": from }));
        page.press(GRID, key);
        let expected: Vec<Value> = to
            .map(|theme| saved_in_alpha(json!({ "theme": theme })))
            .into_iter()
            .collect();
        assert_eq!(page.asked(), expected, "{key} from {from}");
        assert_eq!(picked(&page), [to.unwrap_or(from)], "{key} from {from}");
    }
}

/// Main says it wrote the settings of the project, and they stay as they are.
fn not_kept() -> Value {
    json!({ "config.setProjectOverridesByPath": { "ok": { "persisted": true } } })
}

#[test]
fn a_picked_theme_shows_until_it_is_saved() {
    let mut page = TabPage::open("theme", open_project(), not_kept());
    page.click(&tile("clay"));
    assert_eq!(shown(&page), "clay");
}

#[test]
fn a_preview_ends_with_the_panel() {
    let mut page = theme(json!(null));
    page.inside(|tabs| {
        tabs.app
            .configs
            .set(|configs| configs.set_theme_preview(Some(ThemeMode::Moon)));
    });
    assert_eq!(shown(&page), "moon");
    page.close();
    assert_eq!(shown(&page), "dark");
}

#[test]
fn following_the_system_keeps_the_theme_that_shows() {
    let mut page = theme(json!({ "theme": "moon" }));
    page.click(FOLLOW);
    let asked = page.asked();
    let own = json!({ "theme": "moon", "themeFollowsSystem": true, "themeDark": "moon" });
    assert_eq!(asked[0], saved_in_alpha(own));

    let mut page = theme(json!({ "theme": "clay" }));
    page.click(FOLLOW);
    let own = json!({ "theme": "clay", "themeFollowsSystem": true, "themeLight": "clay" });
    assert_eq!(page.asked()[0], saved_in_alpha(own));
}

#[test]
fn each_side_of_the_pair_is_picked_by_itself() {
    let own = json!({ "themeFollowsSystem": true, "themeDark": "ocean", "themeLight": "mint" });
    let mut page = theme(own.clone());
    assert_eq!(picked(&page), ["ocean", "mint"]);
    assert_eq!(shown(&page), "mint");
    page.inside(|tabs| {
        tabs.app
            .configs
            .set(|configs| configs.system_prefers_dark = true);
    });
    assert_eq!(shown(&page), "ocean");
    assert!(page.asked().is_empty());
    page.click(&tile("sky"));
    assert_eq!(
        page.asked()[0],
        saved_in_alpha(with(own.clone(), json!({ "themeLight": "sky" })))
    );
    // It is of the other side, so the app goes on with the dark one.
    assert_eq!(
        (picked(&page), shown(&page)),
        (vec!["ocean", "sky"], "ocean".to_owned())
    );
    page.click(&tile("ember"));
    assert_eq!(
        (picked(&page), shown(&page)),
        (vec!["ember", "sky"], "ember".to_owned())
    );
    page.asked();
    page.click(FOLLOW);
    let off = json!({ "themeFollowsSystem": false, "theme": "ember", "themeDark": "ember", "themeLight": "sky" });
    assert_eq!(page.asked()[0], saved_in_alpha(off));
}

/// The switch is saved after the tile was picked, so that theme never becomes the one that is saved.
#[test]
fn a_switch_that_lands_after_a_pick_ends_its_preview() {
    let mut page = TabPage::open("theme", open_project(), not_kept());
    page.click(&tile("clay"));
    page.inside(|tabs| {
        tabs.app.configs.set(|configs| {
            configs.config.change(|config| {
                config.theme_follows_system = true;
                config.theme = ThemeMode::Dark.into();
            });
        });
    });
    assert_eq!(page.tabs().app.configs.get().theme_preview, None);
}

const SIZE: &str = "type=number";
const RANGE: &str = "terminal-font-size-range";

/// The Terminal tab. With `holds` main says it saved something, and the settings stay as they are.
fn terminal(own: Value, holds: bool) -> TabPage {
    let answers = if holds {
        json!({ "config.set": { "ok": { "persisted": true } } })
    } else {
        json!({})
    };
    let shells = json!([{ "name": "PowerShell 7", "path": "C:\\pwsh.exe" }]);
    let state = json!({ "global": { "terminal": own }, "shells": shells, "fonts": ["Consolas", "Fira Code"] });
    TabPage::open("terminal", state, answers)
}

fn saves_terminal(own: Value) -> Value {
    saved(json!({ "terminal": own }))
}

/// The setting changes from outside, or an answer comes.
fn size_becomes(page: &mut TabPage, size: f64) {
    page.inside(|tabs| {
        tabs.app.configs.set(|configs| {
            configs
                .global_config
                .change(|config| config.terminal.font_size = Number::new(size));
        });
    });
}

#[test]
fn the_shell_is_saved_and_no_shell_is_none() {
    let mut page = terminal(json!({}), false);
    page.choose("tag=select", "C:\\pwsh.exe");
    assert_eq!(
        page.asked()[0],
        saves_terminal(json!({ "shell": "C:\\pwsh.exe" }))
    );
    page.choose("tag=select", "");
    assert_eq!(page.asked()[0], saves_terminal(json!({ "shell": null })));
}

#[test]
fn a_size_is_saved_with_each_key_while_it_is_in_the_range() {
    let mut page = terminal(json!({}), false);
    assert_eq!(value(&page, SIZE), "14");
    for rejected in ["7", "33", "", "5", "160"] {
        page.type_in(SIZE, rejected);
        assert_eq!(value(&page, SIZE), rejected);
        let is_marked = !rejected.is_empty();
        assert_eq!(page.find(RANGE).is_some(), is_marked, "{rejected}");
        let invalid = page.get(SIZE).attribute("aria-invalid") == Some("true");
        assert_eq!(invalid, is_marked, "{rejected}");
        page.leave(SIZE);
        assert_eq!(value(&page, SIZE), "14");
        assert!(page.asked().is_empty(), "{rejected}");
    }
    for accepted in [8, 32] {
        page.type_in(SIZE, &accepted.to_string());
        assert_eq!(
            page.asked()[0],
            saves_terminal(json!({ "fontSize": accepted }))
        );
        assert!(page.find(RANGE).is_none());
        page.leave(SIZE);
        assert_eq!(value(&page, SIZE), accepted.to_string());
    }
}

#[test]
fn the_range_is_said_in_words() {
    let mut page = terminal(json!({}), false);
    page.type_in(SIZE, "7");
    let message = page.get(RANGE);
    assert_eq!(message.text, "Use 8 to 32.");
    assert_eq!(
        page.get(SIZE).attribute("aria-describedby"),
        message.attribute("id")
    );
}

#[test]
fn a_draft_stays_while_its_own_sizes_are_saved() {
    let mut page = terminal(json!({}), true);
    for text in ["1", "10", "1", "16"] {
        page.type_in(SIZE, text);
    }
    let size = |size: i64| saves_terminal(json!({ "fontSize": size }));
    let asked = page.asked();
    assert!(
        asked.contains(&size(10)) && asked.contains(&size(16)),
        "{asked:?}"
    );
    size_becomes(&mut page, 10.0);
    assert_eq!(value(&page, SIZE), "16");
    size_becomes(&mut page, 16.0);
    assert_eq!(value(&page, SIZE), "16");
    // The setting went past 10, so 10 is somebody else's now.
    page.type_in(SIZE, "160");
    size_becomes(&mut page, 10.0);
    assert_eq!(value(&page, SIZE), "10");
    assert!(page.find(RANGE).is_none());
}

#[test]
fn a_size_on_its_way_is_kept_over_a_key_that_is_rejected() {
    let mut page = terminal(json!({}), true);
    page.type_in(SIZE, "10");
    page.type_in(SIZE, "100");
    size_becomes(&mut page, 10.0);
    assert_eq!(value(&page, SIZE), "100");
    assert!(page.find(RANGE).is_some());
    page.leave(SIZE);
    assert_eq!(value(&page, SIZE), "10");
}

#[test]
fn a_draft_does_not_come_back_with_the_setting_it_was_typed_over() {
    let mut page = terminal(json!({}), false);
    page.type_in(SIZE, "5");
    size_becomes(&mut page, 18.0);
    assert_eq!(value(&page, SIZE), "18");
    size_becomes(&mut page, 14.0);
    assert_eq!(value(&page, SIZE), "14");
    assert!(page.find(RANGE).is_none());
}

#[test]
fn the_colors_are_saved_together_and_can_be_reset() {
    let mut page = terminal(json!({ "colors": { "cursor": "#00ff00" } }), false);
    page.click("terminal-color-swatch-background");
    page.click("background-color=#18181b");
    let colors = json!({ "background": "#18181b", "cursor": "#00ff00" });
    assert_eq!(page.asked()[0], saves_terminal(json!({ "colors": colors })));
    page.click("terminal-colors-reset-all");
    assert_eq!(page.asked()[0], saves_terminal(json!({ "colors": {} })));
}

#[test]
fn a_theme_nobody_knows_has_no_color_to_pick() {
    let state =
        json!({ "global": { "theme": "gone", "terminal": { "colors": { "cursor": "#00ff00" } } } });
    let mut page = TabPage::open("terminal", state, json!({}));
    page.click("terminal-color-swatch-cursor");
    page.click("background-color=");
    assert_eq!(page.asked()[0], saves_terminal(json!({ "colors": {} })));
}

#[test]
fn a_font_can_be_typed_when_the_fonts_cannot_be_listed() {
    const FONT: &str = "terminal-font-family";
    let mut page = TabPage::open("terminal", json!({ "fonts": [] }), json!({}));
    page.asked();
    page.type_in(FONT, "Fira Code");
    assert_eq!(
        page.asked()[0],
        saves_terminal(json!({ "fontFamily": "Fira Code" }))
    );
    assert_eq!(value(&page, FONT), "Fira Code");
}

#[test]
fn a_saved_font_that_is_not_installed_still_shows() {
    let page = terminal(json!({ "fontFamily": "Gone Mono" }), false);
    assert_eq!(value(&page, "terminal-font-family"), "Gone Mono");
}

#[test]
fn the_cursor_is_saved() {
    let mut page = terminal(json!({}), false);
    page.click("text:Underline");
    assert_eq!(
        page.asked()[0],
        saves_terminal(json!({ "cursorStyle": "underline" }))
    );
}

const SIDEBAR: &str = "view.toggleSidebar";
const RESET_ALL: &str = "hotkeys-reset-all";

fn hotkeys(own: Value, answers: Value) -> TabPage {
    TabPage::open(
        "hotkeys",
        json!({ "global": { "hotkeyOverrides": own } }),
        answers,
    )
}

fn row(id: &str) -> String {
    format!("hotkey-row-{id}")
}

#[test]
fn every_combo_that_can_change_is_probed_once() {
    let mut page = hotkeys(json!({ SIDEBAR: "Mod+Shift+G" }), json!({}));
    let asked = page.asked();
    assert_eq!(
        (asked.len(), &asked[0][0]),
        (1, &json!("keybindings.probeGlobal"))
    );
    let combos = asked[0][1][0].as_array().cloned().unwrap_or_default();
    let unique: HashSet<_> = combos.iter().filter_map(Value::as_str).collect();
    assert_eq!(unique.len(), combos.len());
    assert!(combos.contains(&json!("Mod+Shift+G")) && !combos.contains(&json!("")));
    // And again when a hotkey changed.
    page.click(&format!("hotkey-reset-{SIDEBAR}"));
    let asked = page.asked();
    assert_eq!(asked[0], saved(json!({ "hotkeyOverrides": {} })));
    assert_eq!(
        asked.last().map(|asked| &asked[0]),
        Some(&json!("keybindings.probeGlobal"))
    );
}

#[test]
fn the_combos_are_probed_again_after_any_setting_was_saved() {
    let mut page = hotkeys(json!({}), json!({}));
    page.asked();
    let patch = serde_json::from_value(json!({ "autoUpdate": false })).expect("a change");
    page.inside(|tabs| drop(tabs.app.configs.update_config(patch)));
    let asked = page.asked();
    let probes = asked
        .iter()
        .filter(|asked| asked[0] == "keybindings.probeGlobal");
    assert_eq!(probes.count(), 1, "{asked:?}");
}

#[test]
fn a_combo_of_another_program_is_marked() {
    let answers = json!({ "keybindings.probeGlobal": { "ok": { "Mod+Shift+P": "taken", "Mod+B": "available" } } });
    let page = hotkeys(json!({}), answers);
    assert!(page.find("hotkey-taken-commandBar.toggle").is_some());
    assert!(page.find(&format!("hotkey-taken-{SIDEBAR}")).is_none());
    let page = hotkeys(
        json!({}),
        json!({ "keybindings.probeGlobal": { "error": "no" } }),
    );
    assert!(page.find("hotkey-taken-commandBar.toggle").is_none());
    assert!(page.toasts().is_empty());
}

#[test]
fn two_actions_with_one_combo_are_in_conflict() {
    let page = hotkeys(json!({ SIDEBAR: "Mod+Shift+P" }), json!({}));
    for id in [SIDEBAR, "commandBar.toggle"] {
        assert!(
            page.find(&format!("hotkey-conflict-{id}")).is_some(),
            "{id}"
        );
    }
    assert_eq!(
        page.get("hotkey-conflict-summary").text,
        "Conflict detected1"
    );
    // Off macOS the two names of Ctrl are one key.
    let page = hotkeys(json!({ SIDEBAR: "Mod+Tab" }), json!({}));
    for id in [SIDEBAR, "session.cycleNext"] {
        assert!(
            page.find(&format!("hotkey-conflict-{id}")).is_some(),
            "{id}"
        );
    }
    let mac =
        json!({ "platform": "darwin", "global": { "hotkeyOverrides": { SIDEBAR: "Mod+Tab" } } });
    let page = TabPage::open("hotkeys", mac, json!({}));
    assert!(page.find("hotkey-conflict-summary").is_none());
}

#[test]
fn all_hotkeys_are_reset_after_a_question() {
    let mut page = hotkeys(
        json!({ SIDEBAR: "Mod+Shift+G", "commandBar.toggle": "F9" }),
        json!({}),
    );
    page.asked();
    page.click(RESET_ALL);
    page.click("text:Cancel");
    assert!(page.find("text:Reset all").is_none());
    page.click(RESET_ALL);
    page.click("text:Reset all");
    assert_eq!(page.asked()[0], saved(json!({ "hotkeyOverrides": {} })));
    assert!(page.find("text:Reset all").is_none());
    assert!(page.get(RESET_ALL).is_disabled());
}

#[test]
fn a_hotkey_that_is_gone_is_no_change() {
    let page = hotkeys(json!({ "terminal.openLinkInApp": "Mod+Click" }), json!({}));
    assert!(page.get(RESET_ALL).is_disabled());
    assert!(page.find(&row("panel.closeViaHeaderClick")).is_some());
    assert!(page.find(&row("terminal.openLinkInApp")).is_none());
}

#[test]
fn the_keys_of_developers_show_in_a_development_build() {
    let page = hotkeys(json!({}), json!({}));
    assert!(page.find("hotkey-group-Developer").is_none());
    let page = TabPage::open("hotkeys", json!({ "isDev": true }), json!({}));
    assert!(page.find("hotkey-group-Developer").is_some());
}

#[test]
fn one_hotkey_is_reset_and_the_others_stay() {
    let mut page = hotkeys(
        json!({ SIDEBAR: "Mod+Shift+G", "commandBar.toggle": "F9" }),
        json!({}),
    );
    page.asked();
    page.click(&format!("hotkey-reset-{SIDEBAR}"));
    let left = json!({ "hotkeyOverrides": { "commandBar.toggle": "F9" } });
    assert_eq!(page.asked()[0], saved(left));
}

/// `capturingRef` of the original stays on when the field goes, and goes off with Escape.
#[test]
fn a_combo_that_is_still_checked_is_saved_after_the_panel_closed_unless_it_was_cancelled() {
    let probe = "keybindings.probeGlobal";
    for (cancels, answer, saves) in [
        (false, json!({ "F9": "available" }), 1),
        (false, json!({ "F9": "taken" }), 0),
        (true, json!({ "F9": "available" }), 0),
    ] {
        let mut page = hotkeys(json!({ "commandBar.toggle": "F8" }), json!({}));
        page.inside(|tabs| tabs.main.release(probe, json!({})));
        page.click("key-capture-input");
        page.press("key-capture-box", "F9");
        if cancels {
            page.press("key-capture-box", "Escape");
        }
        page.close();
        page.asked();
        page.inside(|tabs| tabs.main.release(probe, answer.clone()));
        let asked = page.asked();
        let saved: Vec<_> = asked
            .iter()
            .filter(|asked| asked[0] == "config.set")
            .collect();
        assert_eq!(saved.len(), saves, "cancels {cancels}, {answer}: {asked:?}");
        if let Some(saved) = saved.first() {
            let overrides = &saved[1][0]["hotkeyOverrides"];
            let combos: HashSet<_> = overrides
                .as_object()
                .into_iter()
                .flatten()
                .map(|(_, combo)| combo)
                .collect();
            assert!(combos.contains(&json!("F9")), "{asked:?}");
        }
    }
}

#[test]
fn a_picked_theme_that_is_not_saved_yet_outlives_the_panel() {
    let mut page = TabPage::open("theme", open_project(), not_kept());
    page.click(&tile("clay"));
    page.close();
    assert_eq!(shown(&page), "clay");
}

/// The original leaves the text alone when it says the same number.
#[test]
fn a_size_keeps_its_zeros_until_it_is_another_size() {
    let mut page = terminal(json!({}), false);
    page.type_in(SIZE, "014");
    page.leave(SIZE);
    assert_eq!(value(&page, SIZE), "014");
    size_becomes(&mut page, 18.0);
    assert_eq!(value(&page, SIZE), "18");
    size_becomes(&mut page, 14.0);
    assert_eq!(value(&page, SIZE), "14");
}
