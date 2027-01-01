use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use dioxus::core::schedule_update;
use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_i18n::t;
use kangentic_shared_domain::agent::{
    ModelDisplayGroup, ModelPickerRows, ModelVersionRow, newer_model_for, plan_model_picker_rows,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{ModelAliasOption, Number};
use kangentic_ui_common::overlays::overlay_popover::OverlayPopover;
use kangentic_ui_common::overlays::popover_position::{PopoverOptions, use_popover_position};
use kangentic_ui_common::{Tooltip, page};
use kangentic_ui_hooks::reactive::use_memo_with;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHECK, CHEVRON_DOWN, X};
use kangentic_ui_utils_board::format::format_tokens::{
    DisplayNames, alias_row_view, build_offered_ids_by_display_name, model_alias_group_heading,
    model_alias_title, model_context_badge_label, model_row_label, model_version_section_label,
};
use web_sys::Element as WebElement;
use web_sys::wasm_bindgen::JsCast;

pub use crate::field_menu::PlaceholderVariant;
use crate::field_menu::{use_field_menu, use_menu_closing};
use crate::rich_text::without_tags;

/// The id behind a typed name, `None` when the text stays as it was typed: nothing was, it is no name of an
/// offered model, or it is the id already.
#[must_use]
pub fn id_for_typed_name(typed: &str, ids_by_name: &HashMap<String, String>) -> Option<String> {
    if typed.is_empty() {
        return None;
    }
    let id = ids_by_name.get(&js::trim(typed).to_lowercase())?;
    (id != typed).then(|| id.clone())
}

/// What the menu shows for a typed text.
#[derive(Debug, Clone, PartialEq)]
struct ShownRows {
    aliases: Vec<ModelAliasOption>,
    groups: Vec<ModelDisplayGroup>,
    versions: Vec<ModelVersionRow>,
    /// Only the folded part has a match, so it opens by itself.
    opens_versions: bool,
}

impl ShownRows {
    fn of(rows: &ModelPickerRows, filter_text: &str, names: &DisplayNames) -> Self {
        let query = filter_text.to_lowercase();
        let matches = |id: &str| {
            id.to_lowercase().contains(&query)
                || model_row_label(id, names).to_lowercase().contains(&query)
        };
        let group_matches = |group: &ModelDisplayGroup| {
            matches(&group.primary_id) || group.one_million_id.as_deref().is_some_and(matches)
        };
        let aliases = rows.alias_rows.iter().filter(|alias| {
            matches(&alias.id) || alias.resolves_to.as_deref().is_some_and(matches)
        });
        let groups = rows.top_groups.iter().filter(|group| group_matches(group));
        let versions = rows.version_rows.iter().filter(|row| match row {
            ModelVersionRow::Group { group, .. } => group_matches(group),
            ModelVersionRow::Pin { id, .. } => matches(id),
        });
        let (aliases, groups): (Vec<_>, Vec<_>) =
            (aliases.cloned().collect(), groups.cloned().collect());
        let versions: Vec<_> = versions.cloned().collect();
        Self {
            opens_versions: !query.is_empty()
                && aliases.is_empty()
                && groups.is_empty()
                && !versions.is_empty(),
            aliases,
            groups,
            versions,
        }
    }
}

/// The folded part of the menu. It starts unfolded when the menu opens on a value that is in it.
#[derive(Default)]
struct VersionSection {
    was_open: Cell<bool>,
    is_expanded: Cell<bool>,
}

/// A field for a model. What is typed is the value at once, and a name is turned into its id when the menu closes
/// or the keyboard leaves. The menu has the agent's floating names, the newest models, and all others folded.
#[component]
pub fn ModelCombobox(
    #[props(into)] value: String,
    onchange: EventHandler<String>,
    available_models: Vec<String>,
    placeholder: Option<String>,
    #[props(into, default)] class: String,
    #[props(into, default = "model-combobox".to_owned())] test_id: String,
    /// Called each time the field gets the keyboard or the menu opens, to look for new models.
    onopen: Option<EventHandler<()>>,
    /// The context size that sessions reported, by base model id.
    #[props(default)]
    context_windows: IndexMap<String, Number>,
    #[props(default)] model_display_names: DisplayNames,
    /// The agent's floating names, such as `opus`.
    #[props(default)]
    model_aliases: Vec<ModelAliasOption>,
    #[props(default)] placeholder_variant: PlaceholderVariant,
) -> Element {
    let clear_label = t!("Clear");
    let mut is_open = use_signal(|| false);
    let mut filter_text = use_signal(String::new);
    // What was typed since the menu opened.
    let mut typed = use_hook(|| CopyValue::new(String::new()));
    let menu = use_field_menu("[data-model-option], [data-model-pinned-toggle]");
    let picker_rows = use_memo_with(
        (available_models.clone(), model_aliases.clone()),
        |(models, aliases)| Rc::new(plan_model_picker_rows(models, aliases)),
    );
    let section = use_hook(|| Rc::new(VersionSection::default()));
    if section.was_open.replace(is_open()) != is_open() {
        let holds_value = !value.is_empty() && picker_rows.version_selectable_ids.contains(&value);
        section.is_expanded.set(is_open() && holds_value);
    }
    let has_options = !available_models.is_empty() || !picker_rows.alias_rows.is_empty();
    let shows_menu = is_open() && has_options;
    let placement = use_popover_position(
        &menu.field,
        &menu.menu,
        shows_menu,
        PopoverOptions::UNDER_FIELD,
    );

    let commit_typed = use_callback({
        let (models, aliases) = (available_models.clone(), model_aliases.clone());
        let names = model_display_names.clone();
        move |()| {
            let typed = typed.replace(String::new());
            if typed.is_empty() {
                return;
            }
            let aliases = aliases.iter().map(|alias| alias.id.clone());
            let offered: Vec<String> = models.iter().cloned().chain(aliases).collect();
            let ids_by_name = build_offered_ids_by_display_name(&offered, &names);
            if let Some(id) = id_for_typed_name(&typed, &ids_by_name) {
                onchange.call(id);
            }
        }
    });
    let close = use_callback(move |()| {
        commit_typed.call(());
        is_open.set(false);
        filter_text.set(String::new());
    });
    use_menu_closing(&menu, is_open(), shows_menu, close);
    let opened = use_callback(move |()| {
        if let Some(onopen) = onopen {
            onopen.call(());
        }
    });
    let onfocusin = use_callback({
        let menu = menu.clone();
        move |_: FocusEvent| {
            if menu.is_given_back() {
                return;
            }
            if has_options {
                is_open.set(true);
            }
            // With nothing to show there is no arrow either, so this alone asks again.
            opened.call(());
        }
    });
    let oninput = use_callback(move |event: FormEvent| {
        typed.set(event.value());
        onchange.call(event.value());
        filter_text.set(event.value());
        is_open.set(true);
    });
    let onkeydown = use_callback({
        let menu = menu.clone();
        move |event: KeyboardEvent| match event.key() {
            Key::Escape | Key::Enter => close.call(()),
            Key::ArrowDown if shows_menu => {
                event.prevent_default();
                menu.enter();
            }
            _ => {}
        }
    });

    let toggle_label = if is_open() {
        t!("Close dropdown")
    } else {
        t!("Open dropdown")
    };
    let selected_label = if value.is_empty() {
        String::new()
    } else {
        model_row_label(&value, &model_display_names)
    };
    let shown = Some(filter_text())
        .filter(|text| is_open() && !text.is_empty())
        .unwrap_or(selected_label);
    let has_text = !shown.is_empty();
    // A floating name is all the field shows, so its tip says which model that is today.
    let value_title = Some(&value)
        .filter(|value| !value.is_empty())
        .and_then(|value| model_alias_title(value, &model_aliases, &model_display_names));
    let placeholder = placeholder.unwrap_or_else(|| t!("Default", context: "placeholder"));
    let menu_test_id = format!("{test_id}-menu");
    let redraw = use_hook(schedule_update);
    let is_expanded = section.is_expanded.get();
    rsx! {
        div {
            onmounted: {
                let field = menu.field.clone();
                move |event| field.keep(&event)
            },
            class: "relative {class}",
            // The keyboard left the field and its menu, with Tab for one.
            onfocusout: {
                let menu = menu.clone();
                move |event: FocusEvent| {
                    let next = next_focus(&event);
                    if !menu.menu.contains(next.as_ref()) && !menu.field.contains(next.as_ref()) {
                        commit_typed.call(());
                    }
                }
            },
            div { class: "flex items-center gap-0 border border-edge-input rounded bg-surface-control",
                Tooltip {
                    label: value_title.unwrap_or_default(),
                    draw: {
                        let input = menu.input.clone();
                        let placeholder_class = placeholder_variant.class();
                        move |tip: Vec<Attribute>| {
                            let input = input.clone();
                            rsx! {
                                input {
                                    onmounted: move |event| input.keep(&event),
                                    r#type: "text",
                                    value: shown.clone(),
                                    oninput: move |event| oninput.call(event),
                                    onfocusin: move |event| onfocusin.call(event),
                                    onkeydown: move |event| onkeydown.call(event),
                                    placeholder: placeholder.clone(),
                                    "data-testid": test_id.clone(),
                                    class: "flex-1 bg-transparent px-3 py-1.5 text-sm text-fg focus:outline-none {placeholder_class}",
                                    ..tip,
                                }
                            }
                        }
                    },
                }
                if has_text {
                    Tooltip {
                        label: clear_label.clone(),
                        draw: {
                            let menu = menu.clone();
                            move |tip: Vec<Attribute>| {
                                let menu = menu.clone();
                                rsx! {
                                    button {
                                        r#type: "button",
                                        onclick: move |event| {
                                            page::stop(&event);
                                            typed.set(String::new());
                                            onchange.call(String::new());
                                            filter_text.set(String::new());
                                            menu.focus_input();
                                        },
                                        class: "p-1 text-fg-faint hover:text-fg-muted transition-colors flex-shrink-0",
                                        "aria-label": clear_label.clone(),
                                        ..tip,
                                        Icon { icon: X, size: 16.0 }
                                    }
                                }
                            }
                        },
                    }
                }
                if has_options {
                    Tooltip {
                        label: toggle_label.clone(),
                        draw: {
                            let menu = menu.clone();
                            move |tip: Vec<Attribute>| {
                                let menu = menu.clone();
                                rsx! {
                                    button {
                                        r#type: "button",
                                        onclick: move |_| {
                                            if is_open() {
                                                close.call(());
                                            } else {
                                                is_open.set(true);
                                                opened.call(());
                                                menu.focus_input();
                                            }
                                        },
                                        class: "p-1.5 text-fg-muted hover:text-fg transition-colors flex-shrink-0 border-l border-edge-input",
                                        "aria-label": toggle_label.clone(),
                                        ..tip,
                                        Icon {
                                            icon: CHEVRON_DOWN,
                                            size: 16.0,
                                            class: if is_open() { "transition-transform rotate-180" } else { "transition-transform" },
                                        }
                                    }
                                }
                            }
                        },
                    }
                }
            }
            OverlayPopover {
                open: shows_menu,
                popover: menu.menu.clone(),
                portal: true,
                transform_origin: placement.center_origin(),
                class: "fixed z-[2147483646] bg-surface-raised border border-edge rounded shadow-lg max-h-[min(16rem,var(--popover-available-height,16rem))] overflow-y-auto",
                role: "listbox",
                "data-testid": menu_test_id,
                ModelComboboxMenu {
                    value,
                    available_models,
                    model_aliases,
                    filter_text: filter_text(),
                    context_windows,
                    model_display_names,
                    is_expanded,
                    ontoggleversions: move |()| {
                        section.is_expanded.set(!section.is_expanded.get());
                        redraw();
                    },
                    // The input does not get the keyboard back: that would open the menu again.
                    onselect: move |model| {
                        typed.set(String::new());
                        onchange.call(model);
                        filter_text.set(String::new());
                        is_open.set(false);
                    },
                    onrowkey: {
                        let menu = menu.clone();
                        move |event: KeyboardEvent| {
                            if !menu.row_key(&event) && event.key() == Key::ArrowRight {
                                focus_in_row(&event, "[data-model-1m]");
                            }
                        }
                    },
                    onchipkey: {
                        let menu = menu.clone();
                        move |event: KeyboardEvent| match event.key() {
                        Key::ArrowLeft => {
                            event.prevent_default();
                            focus_in_row(&event, "[data-model-option]");
                        }
                        Key::ArrowDown | Key::ArrowUp => {
                            if let Some(row) = in_focused_row("[data-model-option]") {
                                event.prevent_default();
                                menu.step_from(&row, event.key() == Key::ArrowDown);
                            }
                        }
                        _ => {}
                        }
                    },
                }
            }
        }
    }
}

/// Where the keyboard goes, `None` when that is nowhere in the page.
fn next_focus(event: &FocusEvent) -> Option<web_sys::Node> {
    let event = event
        .data()
        .downcast::<web_sys::FocusEvent>()?
        .related_target()?;
    event.dyn_into().ok()
}

/// What matches in the row of the button that has the keyboard.
fn in_focused_row(selector: &str) -> Option<WebElement> {
    let row = page::focused()?.closest("[data-model-row]").ok()??;
    row.query_selector(selector).ok()?
}

fn focus_in_row(event: &KeyboardEvent, selector: &str) {
    if let Some(element) = in_focused_row(selector) {
        event.prevent_default();
        page::focus(&element);
    }
}

/// What every row of the menu is given.
#[derive(Clone, PartialEq)]
struct RowsGiven {
    value: String,
    names: DisplayNames,
    context_windows: IndexMap<String, Number>,
    /// The newest model of the value's family, when it is newer than the value.
    newer: Option<String>,
    onselect: EventHandler<String>,
    onrowkey: EventHandler<KeyboardEvent>,
    onchipkey: EventHandler<KeyboardEvent>,
}

/// The rows of a [`ModelCombobox`] for a typed text.
#[component]
pub fn ModelComboboxMenu(
    value: String,
    available_models: Vec<String>,
    #[props(default)] model_aliases: Vec<ModelAliasOption>,
    filter_text: String,
    #[props(default)] context_windows: IndexMap<String, Number>,
    #[props(default)] model_display_names: DisplayNames,
    /// Whether the versions show. They always do when nothing else matches.
    is_expanded: bool,
    ontoggleversions: EventHandler<()>,
    onselect: EventHandler<String>,
    onrowkey: EventHandler<KeyboardEvent>,
    onchipkey: EventHandler<KeyboardEvent>,
) -> Element {
    // Two, because the value changes with each typed character and the rows do not.
    let newer = use_memo_with(
        (value.clone(), available_models.clone()),
        |(value, models)| {
            let value = Some(value).filter(|value| !value.is_empty());
            value.and_then(|value| newer_model_for(value, models))
        },
    );
    let rows = use_memo_with(
        (available_models, model_aliases.clone()),
        |(models, aliases)| Rc::new(plan_model_picker_rows(models, aliases)),
    );
    let shown = ShownRows::of(&rows, &filter_text, &model_display_names);
    if shown.aliases.is_empty() && shown.groups.is_empty() && shown.versions.is_empty() {
        return rsx! {
            div { class: "px-3 py-2 text-xs text-fg-faint text-center",
                {without_tags(&t!("No models match \"{filterText}\"", filterText = filter_text))}
            }
        };
    }
    let given = RowsGiven {
        value,
        names: model_display_names,
        context_windows,
        newer,
        onselect,
        onrowkey,
        onchipkey,
    };
    let shows_versions = is_expanded || shown.opens_versions;
    let version_count = shown.versions.len();
    let groups_class = (!shown.aliases.is_empty()).then_some("border-t border-edge mt-1 pt-1");
    let section_label = model_version_section_label(!rows.alias_rows.is_empty());
    rsx! {
        div { class: "py-1",
            if !shown.aliases.is_empty() {
                div { "data-model-alias-group": "true",
                    div { class: "px-3 pt-1.5 pb-0.5 text-[11px] font-medium text-fg-faint",
                        {model_alias_group_heading()}
                    }
                    for alias in shown.aliases {
                        AliasRow {
                            key: "{alias.id}",
                            alias,
                            aliases: model_aliases.clone(),
                            given: given.clone(),
                        }
                    }
                }
            }
            if !shown.groups.is_empty() {
                div { class: groups_class,
                    for group in shown.groups {
                        GroupRow {
                            key: "{group.primary_id}",
                            group,
                            is_indented: false,
                            given: given.clone(),
                        }
                    }
                }
            }
            if !shown.versions.is_empty() {
                div { class: "border-t border-edge mt-1 pt-1",
                    // It could not fold what the typed text opened, so it is not there then.
                    if !shown.opens_versions {
                        button {
                            r#type: "button",
                            "data-model-pinned-toggle": "true",
                            onclick: move |_| ontoggleversions.call(()),
                            onkeydown: move |event| onrowkey.call(event),
                            class: "w-full flex items-center gap-1 px-3 py-1.5 text-xs text-fg-faint hover:bg-surface-hover focus:bg-surface-hover focus:outline-none transition-colors",
                            Icon {
                                icon: CHEVRON_DOWN,
                                size: 12.0,
                                class: if shows_versions { "transition-transform" } else { "transition-transform -rotate-90" },
                            }
                            "{section_label}"
                            " ("
                            "{version_count}"
                            ")"
                        }
                    }
                    if shows_versions {
                        for row in shown.versions {
                            VersionRow { key: "{version_key(&row)}", row, given: given.clone() }
                        }
                    }
                }
            }
        }
    }
}

fn version_key(row: &ModelVersionRow) -> &str {
    match row {
        ModelVersionRow::Group { group, .. } => &group.primary_id,
        ModelVersionRow::Pin { id, .. } => id,
    }
}

/// "Sonnet 5.5 available", on the row that has the value and on no other.
#[component]
fn NewerHint(given: RowsGiven) -> Element {
    let Some(newer) = &given.newer else {
        return VNode::empty();
    };
    rsx! {
        span {
            "data-model-newer": "true",
            class: "ml-auto pl-2 text-xs text-fg-faint flex-shrink-0",
            {without_tags(&t!("{newerModelLabel} available", newerModelLabel = model_row_label(newer, &given.names)))}
        }
    }
}

/// The mark of the row that has the value, behind everything else in it.
#[component]
fn CurrentRowCheck() -> Element {
    rsx! {
        Icon { icon: CHECK, size: 14.0, class: "mr-3 shrink-0 text-accent" }
    }
}

/// A floating name and the model it runs today.
#[component]
fn AliasRow(alias: ModelAliasOption, aliases: Vec<ModelAliasOption>, given: RowsGiven) -> Element {
    let row = alias_row_view(&alias, &aliases, &given.names);
    let is_selected = alias.id == given.value;
    let RowsGiven {
        onselect, onrowkey, ..
    } = given;
    rsx! {
        div {
            "data-model-row": "true",
            class: "flex items-center hover:bg-surface-hover transition-colors",
            Tooltip {
                label: row.title,
                draw: move |tip: Vec<Attribute>| {
                    let picked = alias.id.clone();
                    rsx! {
                        button {
                            r#type: "button",
                            role: "option",
                            "aria-selected": "{is_selected}",
                            "data-model-option": "true",
                            "data-model-alias": alias.id.clone(),
                            onclick: move |_| onselect.call(picked.clone()),
                            onkeydown: move |event| onrowkey.call(event),
                            class: "flex-1 min-w-0 flex items-center gap-3 text-left px-3 py-1.5 text-sm text-fg focus:bg-surface-hover focus:outline-none",
                            ..tip,
                            span { class: "min-w-16 truncate", "{row.label}" }
                            if let Some(target) = &row.target {
                                span {
                                    "data-model-alias-target": "true",
                                    class: "text-xs text-fg-faint truncate",
                                    "{target}"
                                }
                            }
                        }
                    }
                },
            }
            if is_selected {
                CurrentRowCheck {}
            }
        }
    }
}

/// A model, its context size, and the choice of its larger one.
#[component]
fn GroupRow(group: ModelDisplayGroup, is_indented: bool, given: RowsGiven) -> Element {
    let context_label = model_context_badge_label(&group, &given.context_windows);
    let is_primary = group.primary_id == given.value;
    let is_one_million = group.one_million_id.as_ref() == Some(&given.value);
    let is_current = is_primary || is_one_million;
    let class = if is_indented {
        "flex-1 min-w-0 flex items-center text-left py-1.5 text-sm focus:bg-surface-hover focus:outline-none pl-7 pr-3 text-fg-muted"
    } else {
        "flex-1 min-w-0 flex items-center text-left py-1.5 text-sm focus:bg-surface-hover focus:outline-none px-3 text-fg"
    };
    let label = model_row_label(&group.primary_id, &given.names);
    let RowsGiven {
        onselect,
        onrowkey,
        onchipkey,
        ..
    } = given;
    rsx! {
        div {
            "data-model-row": "true",
            class: "flex items-center hover:bg-surface-hover transition-colors",
            Tooltip {
                label: group.primary_id.clone(),
                draw: move |tip: Vec<Attribute>| {
                    let picked = group.primary_id.clone();
                    rsx! {
                        button {
                            r#type: "button",
                            role: "option",
                            "aria-selected": "{is_primary}",
                            "data-model-option": "true",
                            "data-model-id": group.primary_id.clone(),
                            onclick: move |_| onselect.call(picked.clone()),
                            onkeydown: move |event| onrowkey.call(event),
                            class,
                            ..tip,
                            span { class: "truncate", "{label}" }
                            if is_current {
                                NewerHint { given: given.clone() }
                            }
                        }
                    }
                },
            }
            if let Some(context_label) = context_label {
                Tooltip {
                    label: t!("{contextLabel} context window", contextLabel = context_label.clone()),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        span {
                            "data-model-context-window": "true",
                            class: "mr-2 px-1.5 py-0.5 text-[11px] rounded border border-edge bg-surface text-fg-faint flex-shrink-0",
                            ..tip,
                            "{context_label}"
                        }
                    },
                }
            }
            if let Some(one_million_id) = group.one_million_id.clone() {
                Tooltip {
                    label: one_million_id.clone(),
                    draw: move |tip: Vec<Attribute>| {
                        let picked = one_million_id.clone();
                        rsx! {
                            button {
                                r#type: "button",
                                role: "option",
                                "aria-selected": "{is_one_million}",
                                "data-model-1m": "true",
                                "data-model-id": one_million_id.clone(),
                                onclick: move |_| onselect.call(picked.clone()),
                                onkeydown: move |event| onchipkey.call(event),
                                class: "mr-2 px-1.5 py-0.5 text-[11px] rounded border border-edge bg-surface text-fg-muted hover:text-fg hover:border-fg-faint focus:outline focus:outline-1 focus:outline-fg-faint transition-colors flex-shrink-0",
                                ..tip,
                                // The agents' own word for the size, in every language.
                                "1M"
                            }
                        }
                    },
                }
            }
            if is_current {
                CurrentRowCheck {}
            }
        }
    }
}

/// A row of the folded part: a model, or one dated build of it.
#[component]
fn VersionRow(row: ModelVersionRow, given: RowsGiven) -> Element {
    let id = match row {
        ModelVersionRow::Group { group, .. } => {
            return rsx! {
                GroupRow { group, is_indented: true, given }
            };
        }
        ModelVersionRow::Pin { id, .. } => id,
    };
    let is_selected = id == given.value;
    let label = model_row_label(&id, &given.names);
    let RowsGiven {
        onselect, onrowkey, ..
    } = given;
    rsx! {
        Tooltip {
            label: id.clone(),
            draw: move |tip: Vec<Attribute>| {
                let picked = id.clone();
                rsx! {
                    button {
                        r#type: "button",
                        role: "option",
                        "aria-selected": "{is_selected}",
                        "data-model-option": "true",
                        "data-model-pinned-option": "true",
                        "data-model-id": id.clone(),
                        onclick: move |_| onselect.call(picked.clone()),
                        onkeydown: move |event| onrowkey.call(event),
                        class: "w-full flex items-center text-left pl-7 pr-3 py-1.5 text-sm text-fg-muted hover:bg-surface-hover focus:bg-surface-hover focus:outline-none transition-colors",
                        ..tip,
                        span { class: "min-w-0 flex-1 truncate", "{label}" }
                        if is_selected {
                            NewerHint { given: given.clone() }
                            Icon { icon: CHECK, size: 14.0, class: "ml-2 shrink-0 text-accent" }
                        }
                    }
                }
            },
        }
    }
}
