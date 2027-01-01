//! The theme, or a pair of them that follows the system: `ThemeTab.tsx`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::{Message, msg, t};
use kangentic_shared_types::{
    AppConfig, ConfigPatch, NAMED_THEMES, NamedTheme, OrUnknown, ThemeBase, ThemeChoice, ThemeMode,
};
use kangentic_ui_common::marks::brand_mark::BrandMark;
use kangentic_ui_common::page::{self, ElementRef, Timeout, use_element_ref};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::icon::PALETTE;
use kangentic_ui_settings_panel::app::use_stats_accounts_app;
use kangentic_ui_settings_panel::settings::setting_scope::{SettingScope, use_scoped_update};
use kangentic_ui_settings_panel::settings::settings_card::{CardRow, CardToggleRow, SettingsCard};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::config::Configs;
use kangentic_ui_stores_board::Subscription;
use serde_json::json;

use crate::fields::tile::{change, glyph, ids, tile};

type Theme = OrUnknown<ThemeMode>;

/// The keys of the settings the theme comes from.
pub(crate) fn theme_choice(config: &AppConfig) -> ThemeChoice {
    ThemeChoice {
        theme: config.theme.clone(),
        theme_follows_system: config.theme_follows_system,
        theme_light: config.theme_light.clone(),
        theme_dark: config.theme_dark.clone(),
    }
}

/// A theme nobody knows counts as a light one, as in the original.
fn is_dark(theme: &Theme) -> bool {
    theme
        .known()
        .is_some_and(|theme| theme.base() == ThemeBase::Dark)
}

/// Puts the theme on its own side of the pair that follows the system.
fn pair_patch_for(theme: &Theme) -> ConfigPatch {
    change(
        if is_dark(theme) {
            "themeDark"
        } else {
            "themeLight"
        },
        theme,
    )
}

/// What is saved now where this theme would go.
fn committed_value_for(config: &AppConfig, theme: ThemeMode) -> &Theme {
    if !config.theme_follows_system {
        &config.theme
    } else if theme.base() == ThemeBase::Dark {
        &config.theme_dark
    } else {
        &config.theme_light
    }
}

#[component]
pub fn ThemeTab(config: Shared<AppConfig>) -> Element {
    let app = use_stats_accounts_app();
    let update_project = use_scoped_update(SettingScope::Project);
    let system_prefers_dark = use_store(app.configs.store(), |configs| configs.system_prefers_dark);
    let choice = theme_choice(&config);
    let following = choice.theme_follows_system;
    let set_following = {
        let choice = choice.clone();
        move |value: bool| {
            let mut patch = change("themeFollowsSystem", value);
            if value {
                patch.0.extend(pair_patch_for(&choice.theme).0);
            } else {
                let shown = choice.resolve(system_prefers_dark);
                patch.0.insert("theme".to_owned(), json!(shown));
            }
            update_project.save(patch);
        }
    };
    rsx! {
        div { class: "space-y-4",
            SettingsCard {
                icon: glyph(PALETTE),
                label: t!("Appearance"),
                description: t!("Pick a theme, or follow the system with a light and dark pair."),
                search_ids: ids(["themeFollowsSystem", "theme"]),
                {tile!(CardToggleRow, "themeFollowsSystem", {
                    checked: following,
                    onchange: set_following,
                })}
                {tile!(CardRow, "theme", {
                    ThemeSwatchGrid {
                        choice,
                        oncommit: move |theme: ThemeMode| {
                            update_project.save(if following { pair_patch_for(&theme.into()) } else { change("theme", theme) });
                        },
                    }
                })}
            }
        }
    }
}

const COLUMNS: usize = 3;
/// How long the pointer rests on a tile before the app shows that theme.
const HOVER_PREVIEW_DELAY_MS: i32 = 120;

/// The themes that are light, or those that are dark.
#[derive(Clone, PartialEq)]
struct ThemeGroup {
    base: ThemeBase,
    label: Message,
    themes: Vec<NamedTheme>,
}

fn base_groups() -> [ThemeGroup; 2] {
    [
        (ThemeBase::Dark, msg!("Dark", context: "theme base")),
        (ThemeBase::Light, msg!("Light", context: "theme base")),
    ]
    .map(|(base, label)| ThemeGroup {
        base,
        label,
        themes: NAMED_THEMES
            .into_iter()
            .filter(|theme| theme.id.base() == base)
            .collect(),
    })
}

fn following_group_name(base: ThemeBase) -> String {
    match base {
        ThemeBase::Dark => t!("Dark, when the system is dark"),
        ThemeBase::Light => t!("Light, when the system is light"),
    }
}

/// The theme the app shows while somebody points at a tile, and until a picked one is saved.
struct Preview {
    configs: Configs,
    hover_timer: RefCell<Option<Timeout>>,
    last_commit: Cell<Option<ThemeMode>>,
    /// Waits for the settings to say what was picked. It goes on when the grid is gone.
    landing_watch: RefCell<Option<Subscription>>,
    is_pointer_inside: Cell<bool>,
}

impl Preview {
    fn show(&self, theme: Option<ThemeMode>) {
        self.configs.set(|configs| configs.set_theme_preview(theme));
    }

    fn cancel_pending(&self) {
        drop(self.hover_timer.take());
    }

    fn after_rest(self: &Rc<Self>, theme: ThemeMode) {
        self.cancel_pending();
        let this = Rc::clone(self);
        let timer = Timeout::new(HOVER_PREVIEW_DELAY_MS, move || {
            this.show(Some(theme));
        });
        self.hover_timer.replace(timer);
    }

    fn clear_unless_pending(&self) {
        let state = self.configs.get();
        let is_pending = state.theme_preview.is_some_and(|shown| {
            self.last_commit.get() == Some(shown)
                && *committed_value_for(&state.config, shown) != shown
        });
        if !is_pending {
            self.show(None);
        }
    }

    fn end(&self) {
        self.is_pointer_inside.set(false);
        self.cancel_pending();
        self.clear_unless_pending();
    }

    fn stop_watching(&self) {
        // It is dropped when nothing is borrowed any more.
        let watch = self.landing_watch.take();
        drop(watch);
    }

    fn commit(self: &Rc<Self>, theme: ThemeMode, oncommit: EventHandler<ThemeMode>) {
        self.cancel_pending();
        self.last_commit.set(Some(theme));
        self.show(Some(theme));
        oncommit.call(theme);
        self.stop_watching();
        let following_at_commit = self.configs.get().config.theme_follows_system;
        let this = Rc::clone(self);
        let watch = self.configs.store().subscribe(move |state, _| {
            let landed = *committed_value_for(&state.config, theme) == theme;
            let superseded = state.config.theme_follows_system != following_at_commit;
            if !landed && !superseded {
                return;
            }
            this.stop_watching();
            this.last_commit.set(None);
            if !this.is_pointer_inside.get() && state.theme_preview == Some(theme) {
                this.show(None);
            }
        });
        self.landing_watch.replace(Some(watch));
    }
}

#[component]
fn ThemeSwatchGrid(choice: ThemeChoice, oncommit: EventHandler<ThemeMode>) -> Element {
    let app = use_stats_accounts_app();
    let following = choice.theme_follows_system;
    let preview = use_hook(|| {
        Rc::new(Preview {
            configs: app.configs.clone(),
            hover_timer: RefCell::default(),
            last_commit: Cell::default(),
            landing_watch: RefCell::default(),
            is_pointer_inside: Cell::default(),
        })
    });
    use_drop({
        let preview = preview.clone();
        move || preview.end()
    });
    let groups = if following {
        base_groups()
            .map(|group| {
                let selected = match group.base {
                    ThemeBase::Dark => choice.theme_dark.clone(),
                    ThemeBase::Light => choice.theme_light.clone(),
                };
                (following_group_name(group.base), vec![group], selected)
            })
            .to_vec()
    } else {
        vec![(t!("Theme"), base_groups().to_vec(), choice.theme)]
    };
    let inside = preview.clone();
    let left = preview.clone();
    rsx! {
        div {
            "data-testid": "theme-grid",
            "data-follows-system": following.then_some("true"),
            class: "space-y-2",
            onmouseenter: move |_| inside.is_pointer_inside.set(true),
            onmouseleave: move |_| left.end(),
            for (aria_label, sections, selected) in groups {
                RadioGrid {
                    key: "{aria_label}",
                    aria_label,
                    sections,
                    selected,
                    mute_unselected: following,
                    onselect: {
                        let preview = preview.clone();
                        move |theme| preview.commit(theme, oncommit)
                    },
                    onhover: {
                        let preview = preview.clone();
                        move |theme| preview.after_rest(theme)
                    },
                }
            }
        }
    }
}

/// The next theme after `from` whose name starts with this letter, round to `from` itself.
fn next_by_initial(themes: &[NamedTheme], from: usize, letter: &str) -> Option<usize> {
    let initial = letter.to_ascii_lowercase();
    (1..=themes.len())
        .map(|hop| (from + hop) % themes.len())
        .find(|candidate| {
            themes[*candidate]
                .label
                .to_ascii_lowercase()
                .starts_with(&initial)
        })
}

/// Where a key goes from the tile at `active`. `None` for a key the grid leaves alone, and for a letter no
/// theme starts with.
fn next_index(
    themes: &[NamedTheme],
    active: usize,
    key: &Key,
    modifiers: Modifiers,
) -> Option<usize> {
    let count = themes.len();
    match key {
        Key::ArrowRight => Some((active + 1) % count),
        Key::ArrowLeft => Some((active + count - 1) % count),
        Key::ArrowDown => Some(
            Some(active + COLUMNS)
                .filter(|next| *next < count)
                .unwrap_or(active),
        ),
        Key::ArrowUp => Some(active.checked_sub(COLUMNS).unwrap_or(active)),
        Key::Home => Some(0),
        Key::End => Some(count - 1),
        Key::Character(letter)
            if letter.len() == 1
                && letter.chars().all(|letter| letter.is_ascii_alphabetic())
                && !modifiers.intersects(Modifiers::CONTROL | Modifiers::META | Modifiers::ALT) =>
        {
            next_by_initial(themes, active, letter)
        }
        _ => None,
    }
}

#[component]
fn RadioGrid(
    aria_label: String,
    sections: Vec<ThemeGroup>,
    selected: Theme,
    mute_unselected: bool,
    onselect: EventHandler<ThemeMode>,
    onhover: EventHandler<ThemeMode>,
) -> Element {
    let ordered: Vec<NamedTheme> = sections
        .iter()
        .flat_map(|section| section.themes.clone())
        .collect();
    let grid = use_element_ref();
    let active = ordered.iter().position(|theme| selected == theme.id);
    let active_index = active.unwrap_or_default();
    let on_key_down = {
        let (ordered, grid) = (ordered.clone(), grid.clone());
        move |event: KeyboardEvent| {
            let Some(next) = next_index(&ordered, active_index, &event.key(), event.modifiers())
            else {
                return;
            };
            event.prevent_default();
            event.stop_propagation();
            if next == active_index {
                return;
            }
            let theme = ordered[next].id;
            focus_tile(&grid, theme);
            onselect.call(theme);
        }
    };
    let active_theme = ordered.get(active_index).map(|theme| theme.id);
    rsx! {
        div {
            role: "radiogroup",
            "aria-label": aria_label,
            class: "space-y-2",
            onmounted: move |event| grid.keep(&event),
            onkeydown: on_key_down,
            for section in sections {
                Fragment { key: "{section.base.as_str()}",
                    div { class: "text-xs font-semibold uppercase tracking-wider text-fg-faint pt-1 first:pt-0",
                        {section.label.show()}
                    }
                    div {
                        class: "grid gap-3",
                        style: "grid-template-columns:repeat({COLUMNS}, minmax(0, 1fr))",
                        for theme in section.themes {
                            ThemeTile {
                                key: "{theme.id.as_str()}",
                                id: theme.id,
                                label: theme.label,
                                brand: theme.group == Some("kangentic"),
                                selected: Some(theme.id) == active_theme,
                                muted: mute_unselected && Some(theme.id) != active_theme,
                                onselect: move |()| onselect.call(theme.id),
                                onhover: move |()| onhover.call(theme.id),
                            }
                        }
                    }
                }
            }
        }
    }
}

fn focus_tile(grid: &ElementRef, theme: ThemeMode) {
    let selector = format!("[data-testid='theme-tile-{}']", theme.as_str());
    let tile = grid
        .get()
        .and_then(|grid| grid.query_selector(&selector).ok().flatten());
    if let Some(tile) = tile {
        page::focus(&tile);
    }
}

/// The class that gives a part of the page a theme's colors.
const fn theme_class(theme: ThemeMode) -> &'static str {
    match theme {
        ThemeMode::Dark => "relative block h-full w-full theme-dark bg-surface",
        ThemeMode::Light => "relative block h-full w-full theme-light bg-surface",
        ThemeMode::Rust => "relative block h-full w-full theme-rust bg-surface",
        ThemeMode::Clay => "relative block h-full w-full theme-clay bg-surface",
        ThemeMode::Moon => "relative block h-full w-full theme-moon bg-surface",
        ThemeMode::Forest => "relative block h-full w-full theme-forest bg-surface",
        ThemeMode::Ocean => "relative block h-full w-full theme-ocean bg-surface",
        ThemeMode::Ember => "relative block h-full w-full theme-ember bg-surface",
        ThemeMode::Sand => "relative block h-full w-full theme-sand bg-surface",
        ThemeMode::Mint => "relative block h-full w-full theme-mint bg-surface",
        ThemeMode::Sky => "relative block h-full w-full theme-sky bg-surface",
        ThemeMode::Peach => "relative block h-full w-full theme-peach bg-surface",
    }
}

#[component]
fn ThemeTile(
    id: ThemeMode,
    label: &'static str,
    brand: bool,
    selected: bool,
    muted: bool,
    onselect: EventHandler<()>,
    onhover: EventHandler<()>,
) -> Element {
    let ring = if selected {
        "border-edge ring-2 ring-accent ring-offset-2 ring-offset-surface-raised"
    } else {
        "border-edge group-hover:border-edge-input"
    };
    let fade = if muted {
        "opacity-55 group-hover:opacity-100 group-focus-visible:opacity-100"
    } else {
        ""
    };
    rsx! {
        button {
            r#type: "button",
            role: "radio",
            "aria-checked": "{selected}",
            tabindex: if selected { "0" } else { "-1" },
            "aria-label": label,
            onclick: move |_| onselect.call(()),
            onmouseenter: move |_| onhover.call(()),
            "data-testid": "theme-tile-{id.as_str()}",
            "data-selected": "{selected}",
            "data-muted": muted.then_some("true"),
            class: "group flex w-full min-w-0 flex-col gap-1.5 text-left focus:outline-none",
            span { class: "block h-[60px] overflow-hidden rounded-md border transition-[box-shadow,opacity] {ring} {fade} group-focus-visible:outline group-focus-visible:outline-4 group-focus-visible:outline-offset-4 group-focus-visible:outline-accent/30",
                span { "aria-hidden": "true", class: theme_class(id),
                    span { class: "absolute left-2 top-2 bottom-2 w-[60%] rounded border border-edge bg-surface-raised",
                        span { class: "absolute left-2 top-2 h-[5px] w-1/2 rounded-full bg-fg" }
                        span { class: "absolute left-2 top-[18px] h-[5px] w-1/3 rounded-full bg-fg-muted" }
                        span { class: "absolute left-2 top-[29px] h-[5px] w-[42%] rounded-full bg-fg-muted opacity-55" }
                    }
                    span { class: "absolute right-2.5 bottom-2.5 h-[11px] w-7 rounded-full bg-accent" }
                    if brand {
                        BrandMark { class: "absolute right-2 top-2 h-3.5 w-3.5 text-fg-muted" }
                    }
                }
            }
            span { class: if selected { "truncate text-xs font-medium text-fg" } else { "truncate text-xs text-fg-muted group-hover:text-fg-secondary" },
                {label}
            }
        }
    }
}
