//! The shell, the font, the cursor and the colors of every terminal: `TerminalTab.tsx`.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::core::{current_scope_id, schedule_update};
use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::terminal::native_terminal_defaults;
use kangentic_shared_types::{
    AppConfig, Number, ShellGetAvailableResultItem, TerminalColorOverrides, TerminalCursorStyle,
    ThemeMode,
};
use kangentic_ui_backlog::manage_labels::color_picker_popover::{
    ColorPickerPopover, PRESET_COLORS,
};
use kangentic_ui_common::badges::pill::{Pill, PillSize, Trans};
use kangentic_ui_common::overlays::tooltip::Tooltip;
use kangentic_ui_common::page::use_element_ref;
use kangentic_ui_dialogs::font_combobox::FontCombobox;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{ROTATE_CCW, SQUARE_TERMINAL};
use kangentic_ui_settings_panel::app::use_stats_accounts_app;
use kangentic_ui_settings_panel::settings::setting_scope::{SettingScope, use_scoped_update};
use kangentic_ui_settings_panel::settings::settings_card::{CardChoiceRow, CardRow, SettingsCard};
use kangentic_ui_settings_panel::settings::shared::{INPUT_CLASS, Select, SelectOption};
use kangentic_ui_stores::Shared;
use kangentic_ui_utils_text::terminal::terminal_font::{
    TERMINAL_FONT_SIZE_MAX, TERMINAL_FONT_SIZE_MIN,
};

use crate::app::use_settings_tabs_app;
use crate::fields::tile::{change, choice, filled, glyph, ids, saves, tile};
use crate::theme_tab::theme_choice;

/// A color of the terminal that can be changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalColorKey {
    Background,
    Foreground,
    Cursor,
}

impl TerminalColorKey {
    const ALL: [Self; 3] = [Self::Background, Self::Foreground, Self::Cursor];

    const fn as_str(self) -> &'static str {
        match self {
            Self::Background => "background",
            Self::Foreground => "foreground",
            Self::Cursor => "cursor",
        }
    }

    fn label(self) -> String {
        match self {
            Self::Background => t!("Background"),
            Self::Foreground => t!("Foreground"),
            Self::Cursor => t!("Cursor"),
        }
    }

    fn change_label(self) -> String {
        match self {
            Self::Background => t!("Change background"),
            Self::Foreground => t!("Change foreground"),
            Self::Cursor => t!("Change cursor"),
        }
    }

    const fn of(self, colors: &mut TerminalColorOverrides) -> &mut Option<String> {
        match self {
            Self::Background => &mut colors.background,
            Self::Foreground => &mut colors.foreground,
            Self::Cursor => &mut colors.cursor,
        }
    }
}

/// The color of the app's theme that goes with this one of the terminal.
#[must_use]
pub const fn get_theme_match_color(key: TerminalColorKey, theme: ThemeMode) -> &'static str {
    match key {
        TerminalColorKey::Background => theme.background(),
        TerminalColorKey::Foreground | TerminalColorKey::Cursor => theme.foreground(),
    }
}

/// The picker's colors, with the default and the theme's in front. There are always as many, so that they
/// fill its rows.
#[must_use]
pub fn presets_with_default_first(default_color: &str, theme_match_color: &str) -> Vec<String> {
    let last = PRESET_COLORS.len() - 1;
    let (first, rest) = if theme_match_color == default_color {
        (vec![default_color], &PRESET_COLORS[..last])
    } else {
        (
            vec![default_color, theme_match_color],
            &PRESET_COLORS[1..last],
        )
    };
    let presets = first.into_iter().chain(rest.iter().copied());
    presets.map(str::to_owned).collect()
}

#[component]
fn ColorSwatchField(
    color_key: TerminalColorKey,
    value: String,
    default_color: String,
    theme_match_color: String,
    onchange: EventHandler<String>,
) -> Element {
    let mut show_picker = use_signal(|| false);
    let button = use_element_ref();
    let change_label = color_key.change_label();
    let swatch = {
        let (button, value, name) = (button.clone(), value.clone(), change_label.clone());
        move |tip: Vec<Attribute>| {
            let button = button.clone();
            rsx! {
                button {
                    r#type: "button",
                    onmounted: move |event| button.keep(&event),
                    onclick: move |_| show_picker.toggle(),
                    "aria-label": name.clone(),
                    "data-testid": "terminal-color-swatch-{color_key.as_str()}",
                    class: "w-8 h-8 rounded-md border border-edge-input hover:border-fg-muted hover:scale-105 transition-all shadow-sm",
                    style: "background-color:{value}",
                    ..tip,
                }
            }
        }
    };
    rsx! {
        div { class: "flex flex-col items-center gap-1.5 w-16",
            Tooltip { label: change_label, enabled: !show_picker(), draw: swatch }
            span { class: "text-[11px] text-fg-faint text-center leading-tight", {color_key.label()} }
            if show_picker() {
                ColorPickerPopover {
                    color: value,
                    trigger: button,
                    onchange,
                    onclose: move |()| show_picker.set(false),
                    preset_colors: presets_with_default_first(&default_color, &theme_match_color),
                }
            }
        }
    }
}

/// What is typed in the field of the font size and is not the setting yet.
#[derive(Clone)]
struct FontSizeDraft {
    text: String,
    /// The setting when it was typed.
    seen_value: f64,
    /// The sizes that were saved since and that the settings do not say yet.
    pending_values: Vec<f64>,
}

/// The number a text says, when the setting can be it.
fn size_in_range(text: &str) -> Option<f64> {
    let size = text.parse::<f64>().ok()?;
    (TERMINAL_FONT_SIZE_MIN..=TERMINAL_FONT_SIZE_MAX)
        .contains(&size)
        .then_some(size)
}

#[expect(clippy::float_cmp, reason = "a size is saved as it was typed")]
fn is_at(size: f64, value: f64) -> bool {
    size == value
}

#[component]
fn FontSizeField(value: f64, default_size: f64, oncommit: EventHandler<f64>) -> Element {
    let draft = use_hook(|| Rc::new(RefCell::new(None::<FontSizeDraft>)));
    // What stood in the field when it was left. React writes no number over a text that says the same one, such as `014`.
    let left = use_hook(|| Rc::new(RefCell::new(None::<String>)));
    let redraw = use_hook(schedule_update);
    let range_message_id: Rc<str> =
        use_hook(|| format!("font-size-range-{}", current_scope_id().0).into());
    // A setting that changed from outside ends the draft.
    draft.borrow_mut().take_if(|draft| {
        !is_at(draft.seen_value, value)
            && !draft.pending_values.iter().any(|size| is_at(*size, value))
    });
    left.borrow_mut()
        .take_if(|text| !text.parse().is_ok_and(|size| is_at(size, value)));
    let typed = draft.borrow().as_ref().map(|draft| draft.text.clone());
    let out_of_range = typed
        .as_ref()
        .is_some_and(|text| !text.is_empty() && size_in_range(text).is_none());
    let on_input = {
        let (draft, left, redraw) = (Rc::clone(&draft), Rc::clone(&left), redraw.clone());
        move |event: FormEvent| {
            left.take();
            let text = event.value();
            let committed = size_in_range(&text);
            let in_flight = draft.borrow_mut().take();
            let mut pending_values = in_flight
                .map(|draft| draft.pending_values)
                .unwrap_or_default();
            // What the settings have passed does not come any more.
            if let Some(settled) = pending_values.iter().position(|size| is_at(*size, value)) {
                pending_values.drain(..settled);
            }
            pending_values.extend(committed);
            draft.replace(Some(FontSizeDraft {
                text,
                seen_value: value,
                pending_values,
            }));
            redraw();
            if let Some(size) = committed {
                oncommit.call(size);
            }
        }
    };
    let shown = typed.or_else(|| left.borrow().clone());
    rsx! {
        input {
            r#type: "number",
            value: shown.unwrap_or_else(|| value.to_string()),
            oninput: on_input,
            onblur: move |_| {
                if let Some(draft) = draft.take() {
                    left.replace(Some(draft.text));
                }
                redraw();
            },
            min: "{TERMINAL_FONT_SIZE_MIN}",
            max: "{TERMINAL_FONT_SIZE_MAX}",
            "aria-invalid": "{out_of_range}",
            "aria-describedby": out_of_range.then(|| range_message_id.to_string()),
            placeholder: "{default_size}",
            class: if out_of_range { "{INPUT_CLASS} border-warning focus:border-warning" } else { "{INPUT_CLASS} " },
        }
        if out_of_range {
            span {
                id: "{range_message_id}",
                "data-testid": "terminal-font-size-range",
                class: "text-[11px] text-warning",
                {t!("Use {TERMINAL_FONT_SIZE_MIN} to {TERMINAL_FONT_SIZE_MAX}.", TERMINAL_FONT_SIZE_MIN = TERMINAL_FONT_SIZE_MIN, TERMINAL_FONT_SIZE_MAX = TERMINAL_FONT_SIZE_MAX)}
            }
        }
    }
}

#[component]
pub fn TerminalTab(
    config: Shared<AppConfig>,
    global_config: Shared<AppConfig>,
    shells: Rc<Vec<ShellGetAvailableResultItem>>,
    fonts: Rc<Vec<String>>,
) -> Element {
    let app = use_stats_accounts_app();
    let tabs = use_settings_tabs_app();
    let update_global = use_scoped_update(SettingScope::Global);
    let system_prefers_dark = use_store(app.configs.store(), |configs| configs.system_prefers_dark);
    let theme = theme_choice(&config).resolve(system_prefers_dark);
    // A theme nobody knows has no color. The original offers that as a button with none, and saves none for it.
    let theme_match_color = move |key| {
        theme
            .known()
            .map_or("", |theme| get_theme_match_color(key, theme))
    };
    let terminal = &global_config.terminal;
    let defaults = native_terminal_defaults(&tabs.computer.platform);
    let mut shell_options = vec![SelectOption::new("", t!("Auto-detect"))];
    shell_options.extend(
        shells
            .iter()
            .map(|shell| SelectOption::new(shell.path.clone(), shell.name.clone())),
    );
    let colors = terminal.colors.clone();
    let swatches = TerminalColorKey::ALL.map(|key| {
        let default_color = tabs.open.terminal_default_color(key);
        let own = key.of(&mut colors.clone()).take().and_then(filled);
        let colors = colors.clone();
        rsx! {
            ColorSwatchField {
                key: "{key.as_str()}",
                color_key: key,
                value: own.unwrap_or_else(|| default_color.to_owned()),
                default_color,
                theme_match_color: theme_match_color(key),
                onchange: move |color| {
                    let mut colors = colors.clone();
                    *key.of(&mut colors) = filled(color);
                    update_global.save(change("terminal.colors", colors));
                },
            }
        }
    });
    let reset = rsx! {
        Pill {
            size: PillSize::Sm,
            onclick: move |_| update_global.save(change("terminal.colors", TerminalColorOverrides::default())),
            class: "text-fg-muted bg-surface-hover/50 hover:bg-surface-hover hover:text-fg-secondary transition-colors",
            "data-testid": "terminal-colors-reset-all",
            Icon { icon: ROTATE_CCW, size: 14.0 }
            " "
            Trans { {t!("Reset to default")} }
        }
    };
    rsx! {
        div { class: "space-y-4",
            SettingsCard {
                icon: glyph(SQUARE_TERMINAL),
                label: t!("Terminal"),
                description: t!("The shell, font, cursor and colors every terminal uses."),
                search_ids: ids([
                    "terminal.shell",
                    "terminal.fontSize",
                    "terminal.fontFamily",
                    "terminal.cursorStyle",
                    "terminal.colors",
                ]),
                {tile!(CardRow, "terminal.shell", {
                    Select {
                        value: terminal.shell.clone().unwrap_or_default(),
                        options: shell_options,
                        onchange: move |shell: String| update_global.save(change("terminal.shell", filled(shell))),
                    }
                })}
                {tile!(CardRow, "terminal.fontSize", {
                    FontSizeField {
                        value: terminal.font_size.get(),
                        default_size: defaults.font_size.get(),
                        oncommit: move |size: f64| update_global.save(change("terminal.fontSize", Number::new(size))),
                    }
                })}
                {tile!(CardRow, "terminal.fontFamily", {
                    FontCombobox {
                        value: terminal.font_family.clone(),
                        onchange: saves(update_global, "terminal.fontFamily"),
                        fonts: fonts.to_vec(),
                        placeholder: defaults.font_family,
                        test_id: "terminal-font-family",
                    }
                })}
                {tile!(CardChoiceRow, "terminal.cursorStyle", {
                    options: vec![
                        choice(TerminalCursorStyle::Block, t!("Block", context: "cursor style"), None),
                        choice(TerminalCursorStyle::Underline, t!("Underline", context: "cursor style"), None),
                        choice(TerminalCursorStyle::Bar, t!("Bar", context: "cursor style"), None),
                    ],
                    value: terminal.cursor_style.clone(),
                    onchange: saves(update_global, "terminal.cursorStyle"),
                    test_id: "terminal-cursor-style-choice",
                })}
                {tile!(CardRow, "terminal.colors", {
                    trailing: reset,
                    div { class: "flex flex-wrap gap-x-2 gap-y-3", {swatches.into_iter()} }
                })}
            }
        }
    }
}

/// The cases of `tests/unit/terminal-tab-color-presets.test.ts`.
#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn a_color_goes_with_the_background_or_the_text_of_the_theme() {
        for theme in [ThemeMode::Dark, ThemeMode::Light] {
            let color = |key| get_theme_match_color(key, theme);
            assert_eq!(color(TerminalColorKey::Background), theme.background());
            assert_eq!(color(TerminalColorKey::Foreground), theme.foreground());
            assert_eq!(color(TerminalColorKey::Cursor), theme.foreground());
        }
    }

    #[test]
    fn the_default_and_the_color_of_the_theme_come_first() {
        let last = PRESET_COLORS.len() - 1;
        let same = presets_with_default_first("#e4e4e7", "#e4e4e7");
        assert_eq!(same, [&["#e4e4e7"], &PRESET_COLORS[..last]].concat());
        let two = presets_with_default_first("#0c0c0c", "#18181b");
        assert_eq!(
            two,
            [&["#0c0c0c", "#18181b"], &PRESET_COLORS[1..last]].concat()
        );
        for presets in [same, two] {
            assert_eq!(presets.len(), PRESET_COLORS.len());
            assert_eq!(presets.iter().collect::<HashSet<_>>().len(), presets.len());
        }
    }
}
