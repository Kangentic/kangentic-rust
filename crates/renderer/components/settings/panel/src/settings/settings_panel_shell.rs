//! The frame of the settings panel: `SettingsPanelShell` of `shared.tsx`.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_i18n::t;
use kangentic_ui_common::badges::count_badge::{CountBadge, CountBadgeSize, CountBadgeVariant};
use kangentic_ui_common::layout::app_chrome::BESIDE_RAIL_CLASS;
use kangentic_ui_common::overlays::overlay_entry::use_register_open_overlay;
use kangentic_ui_common::overlays::overlay_phase::{OverlayVariant, use_overlay_phase};
use kangentic_ui_common::page::{self, WebEvent as _};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{SEARCH, X};
use wasm_bindgen::JsCast as _;

use super::app_settings_panel::tab_icon;
use super::settings_tabs::{SettingsTab, SettingsTabCategory, SettingsTabTier};
use crate::app::use_stats_accounts_app;

/// The panel around the tabs: its head, its search and the list of tabs.
///
/// In the original the tabs and the search are optional. Nothing there leaves them out.
#[component]
pub fn SettingsPanelShell(
    onclose: EventHandler<()>,
    children: Element,
    project_switcher: Option<Element>,
    tabs: &'static [SettingsTab],
    active_tab: SettingsTab,
    ontabchange: EventHandler<SettingsTab>,
    search_query: String,
    onsearchchange: EventHandler<String>,
    /// How many settings of each tab the search found.
    tab_match_counts: Rc<IndexMap<SettingsTab, usize>>,
    is_searching: bool,
) -> Element {
    let overlay = use_overlay_phase(OverlayVariant::Panel, false, move || onclose.call(()));
    let backdrop = page::use_element_ref();
    let panel = page::use_element_ref();
    let search_input = page::use_element_ref();
    let is_press_beside = use_hook(|| Rc::new(Cell::new(false)));
    let app = use_stats_accounts_app();
    let status_bar_visible =
        use_store(app.configs.store(), |state| state.config.status_bar_visible);
    use_register_open_overlay(true);

    page::use_document_bubble(true, "keydown", {
        let (panel, search_input) = (panel.clone(), search_input.clone());
        move |event| {
            let Some(key) = event.dyn_ref::<web_sys::KeyboardEvent>() else {
                return;
            };
            if (key.ctrl_key() || key.meta_key()) && key.key() == "f" {
                key.prevent_default();
                if let Some(search_input) = search_input.get() {
                    page::focus(&search_input);
                }
                return;
            }
            if key.key() != "Escape" {
                return;
            }
            // A dialog over the panel closes first.
            let in_panel = panel.get().and_then(|panel| {
                let found = panel.query_selector("[data-base-dialog]");
                found.ok().flatten()
            });
            let in_layer = page::document().and_then(|document| {
                let found = document.query_selector("[data-settings-layer] [data-base-dialog]");
                found.ok().flatten()
            });
            if in_panel.or(in_layer).is_some() {
                return;
            }
            if is_searching {
                onsearchchange.call(String::new());
            } else {
                overlay.request_close();
            }
        }
    });

    let is_beside = {
        let backdrop = backdrop.clone();
        move |event: &MouseEvent| {
            let target = event.web().and_then(|event| page::target_node(&event));
            target.is_some() && target == backdrop.get().map(Into::into)
        }
    };
    let press = {
        let (is_beside, is_press_beside) = (is_beside.clone(), Rc::clone(&is_press_beside));
        move |event: MouseEvent| is_press_beside.set(is_beside(&event))
    };
    let release = move |event: MouseEvent| {
        if is_press_beside.replace(false) && is_beside(&event) {
            overlay.request_close();
        }
    };

    let bottom = if status_bar_visible {
        "bottom-9"
    } else {
        "bottom-0"
    };
    let (backdrop_class, content_class) = (overlay.backdrop_class(), overlay.content_class());
    let animated = panel.clone();
    let has_project_tabs = tabs
        .iter()
        .any(|tab| tab.category() == SettingsTabCategory::Project);
    rsx! {
        div {
            onmounted: move |event| backdrop.keep(&event),
            class: "fixed {BESIDE_RAIL_CLASS} right-0 top-10 {bottom} overflow-hidden bg-black/50 z-50 {backdrop_class}",
            onmousedown: press,
            onmouseup: release,
            div {
                onmounted: move |event| panel.keep(&event),
                class: "absolute left-2 top-2 bottom-2 w-max min-w-[720px] max-w-[calc(100%-1rem)] overflow-hidden rounded-xl bg-surface-raised border border-edge shadow-2xl flex flex-col {content_class}",
                onanimationend: move |event| overlay.animation_ended(&event, &animated),
                onmousedown: move |event| page::stop(&event),
                "data-testid": "settings-panel",
                div { class: "flex-shrink-0 border-b border-edge",
                    div { class: "flex items-center justify-between px-6 py-4",
                        div { class: "flex items-center gap-3",
                            h2 { class: "text-base font-semibold text-fg", {t!("Settings")} }
                            {project_switcher}
                        }
                        button {
                            onclick: move |_| overlay.request_close(),
                            aria_label: t!("Close settings"),
                            class: "p-1.5 text-fg-faint hover:text-fg-tertiary hover:bg-surface-hover rounded transition-colors",
                            Icon { icon: X, size: 16.0 }
                        }
                    }
                }
                div { class: "flex-shrink-0 px-6 py-3 border-b border-edge",
                    div { class: "relative",
                        Icon {
                            icon: SEARCH,
                            size: 16.0,
                            class: "absolute left-3 top-1/2 -translate-y-1/2 text-fg-faint pointer-events-none",
                        }
                        input {
                            onmounted: move |event| search_input.keep(&event),
                            r#type: "text",
                            value: search_query.clone(),
                            oninput: move |event| onsearchchange.call(event.value()),
                            placeholder: t!("Search settings..."),
                            "data-testid": "settings-search",
                            class: "w-full bg-surface-control border border-edge-input rounded pl-9 pr-9 py-1.5 text-sm text-fg-tertiary placeholder-fg-muted focus:outline-none focus:border-accent",
                        }
                        if !search_query.is_empty() {
                            // The original gives this button no name.
                            button {
                                onclick: move |_| onsearchchange.call(String::new()),
                                class: "absolute right-2.5 top-1/2 -translate-y-1/2 p-0.5 text-fg-faint hover:text-fg-tertiary rounded transition-colors",
                                Icon { icon: X, size: 14.0 }
                            }
                        }
                    }
                }
                div { class: "flex-1 flex overflow-hidden",
                    div {
                        "data-testid": "settings-tab-list",
                        class: "min-w-44 flex-shrink-0 border-r border-edge pt-3 pb-2 space-y-0.5 overflow-y-auto",
                        for (index , tab) in tabs.iter().copied().enumerate() {
                            TabRow {
                                key: "{tab.as_str()}",
                                tab,
                                before: index.checked_sub(1).and_then(|before| tabs.get(before).copied()),
                                has_project_tabs,
                                is_active: tab == active_tab,
                                match_count: is_searching.then(|| tab_match_counts.get(&tab).copied().unwrap_or(0)),
                                onpick: ontabchange,
                            }
                        }
                    }
                    div { class: "w-[544px] min-w-0 flex-grow flex flex-col overflow-hidden",
                        div {
                            "data-testid": "settings-content",
                            class: "flex-1 overflow-y-auto px-6 py-6 space-y-4",
                            {children}
                        }
                    }
                }
            }
        }
    }
}

/// A tab, with the headings that come before it.
#[component]
fn TabRow(
    tab: SettingsTab,
    /// The tab over this one.
    #[props(!optional)]
    before: Option<SettingsTab>,
    has_project_tabs: bool,
    is_active: bool,
    /// How many settings the search found here. `None` with no search.
    #[props(!optional)]
    match_count: Option<usize>,
    onpick: EventHandler<SettingsTab>,
) -> Element {
    let is_system = tab.category() == SettingsTabCategory::System;
    let is_first_system =
        is_system && before.map(SettingsTab::category) != Some(SettingsTabCategory::System);
    let is_new_tier = tab.tier() != before.and_then(SettingsTab::tier);
    let tier_label = tab
        .tier()
        .filter(|_| is_system && is_new_tier)
        .and_then(SettingsTabTier::label);
    let has_no_matches = match_count == Some(0);
    let look = if has_no_matches {
        "opacity-40 cursor-default text-fg-muted"
    } else if is_active {
        "text-fg bg-surface-hover font-medium"
    } else {
        "text-fg-muted hover:text-fg-secondary hover:bg-surface-hover/50"
    };
    let id = tab.as_str();
    rsx! {
        if before.is_none() && has_project_tabs {
            div { class: "text-[10px] uppercase tracking-widest text-fg-faint font-semibold px-4 pt-1 pb-1",
                {t!("Project", context: "settings tab group")}
            }
        }
        if is_first_system {
            div { class: "border-t border-edge mt-2" }
            div { class: "text-[10px] uppercase tracking-widest text-fg-faint font-semibold px-4 pt-2 pb-1",
                {t!("System", context: "settings tab group")}
            }
        }
        if let Some(tier_label) = tier_label {
            div { class: "text-[10px] uppercase tracking-widest text-fg-faint font-semibold px-4 pt-3 pb-1",
                {tier_label.show()}
            }
        }
        button {
            "data-testid": "settings-tab-{id}",
            onclick: move |_| {
                if !has_no_matches {
                    onpick.call(tab);
                }
            },
            class: "w-full flex items-center gap-2.5 pl-4 pr-2 py-2 text-sm transition-colors {look}",
            Icon { icon: tab_icon(tab), size: 16.0, class: if is_active && !has_no_matches { "text-accent" } else { "" } }
            span { class: "flex flex-1 items-center gap-1.5 text-left",
                span { class: "whitespace-nowrap", {tab.label().show()} }
                span { class: "inline-flex min-w-7 flex-shrink-0",
                    if let Some(count) = match_count.filter(|count| *count > 0) {
                        CountBadge {
                            count,
                            variant: CountBadgeVariant::Tinted,
                            size: CountBadgeSize::Pill,
                            test_id: "settings-search-count-{id}",
                        }
                    }
                }
            }
        }
    }
}
