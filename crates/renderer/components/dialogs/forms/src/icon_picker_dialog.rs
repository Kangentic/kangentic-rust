use std::collections::HashSet;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::dialogs::base_dialog::BaseDialog;
use kangentic_ui_common::layout::pieces::use_in_pieces;
use kangentic_ui_common::marks::swimlane_icons::use_icon_registry;
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_common::page;
use kangentic_ui_kit::icon::{SEARCH, SMILE};
use kangentic_ui_kit::{Icon, IconData};
use kangentic_ui_stores_board::screen::{Life, Screens, use_effect_on};
use kangentic_ui_utils_text::look::icon_registry::{CatalogIcon, canonical_icon_name};
use kangentic_ui_utils_text::look::tooltip::tip_label;

use crate::rich_text::without_tags;

const DEFAULT_ACCENT: &str = "#3b82f6";

/// More than the list shows at once in a window of 2,000 pixels.
const PIECE: usize = 264;

/// The icons the picker can show.
#[derive(Clone, PartialEq)]
enum AllIcons {
    Loading,
    Loaded(Rc<[Rc<CatalogIcon>]>),
    Failed,
}

/// Every icon of the catalog. One that failed to load is not asked for again.
fn use_all_icons() -> AllIcons {
    let (registry, outside) = (use_icon_registry(), use_outside());
    let mut icons = use_signal(|| match registry.loaded_catalog() {
        Some(catalog) => AllIcons::Loaded(catalog.icons().into()),
        None => AllIcons::Loading,
    });
    let is_loaded = matches!(*icons.read(), AllIcons::Loaded(_));
    use_effect_on(is_loaded, move |is_loaded| {
        if *is_loaded {
            return None;
        }
        let life = Life::default();
        let end = life.clone().end_on_drop();
        let catalog = registry.load_catalog();
        Screens::here().spawn(async move {
            let loaded = catalog.await;
            if let Err(error) = &loaded {
                outside.report_renderer_failure("icon_picker", "catalog_load", error);
            }
            if !life.is_over() {
                icons.set(match loaded {
                    Ok(catalog) => AllIcons::Loaded(catalog.icons().into()),
                    Err(_) => AllIcons::Failed,
                });
            }
        });
        Some(end)
    });
    icons()
}

/// The icons whose name or label has the typed text in it, spaces included.
fn matching(icons: &[Rc<CatalogIcon>], query: &str) -> Vec<Rc<CatalogIcon>> {
    if js::trim(query).is_empty() {
        return icons.to_vec();
    }
    let query = query.to_lowercase();
    let matches = |icon: &&Rc<CatalogIcon>| {
        icon.name.contains(&query) || icon.label.to_lowercase().contains(&query)
    };
    icons.iter().filter(matches).cloned().collect()
}

/// Picks one of all icons by its name, or none.
#[component]
pub fn IconPickerDialog(
    onclose: EventHandler<()>,
    onselect: EventHandler<Option<String>>,
    selected_icon: Option<String>,
    #[props(into, default = DEFAULT_ACCENT.to_owned())] accent_color: String,
    /// The icons other columns have. They cannot be picked.
    #[props(default)]
    used_icons: HashSet<String>,
    /// Leaves out the choice of no icon.
    #[props(default)]
    hide_none: bool,
) -> Element {
    let none_label = t!("None", context: "icon option");
    let mut query = use_signal(String::new);
    let all = use_all_icons();
    let icons: &[Rc<CatalogIcon>] = match &all {
        AllIcons::Loaded(icons) => icons,
        AllIcons::Loading | AllIcons::Failed => &[],
    };
    let filtered = matching(icons, &query.read());
    let drawn = use_in_pieces(filtered.len(), PIECE);
    let has_no_match = filtered.is_empty() && !query.read().is_empty();
    let selected_name = selected_icon.as_deref().map(canonical_icon_name);
    let none_class = if selected_icon.is_none() {
        "w-8 h-8 rounded flex items-center justify-center border transition-all border-white bg-surface-hover"
    } else {
        "w-8 h-8 rounded flex items-center justify-center border transition-all border-transparent text-fg-muted hover:text-fg-secondary hover:bg-surface-raised"
    };
    rsx! {
        BaseDialog {
            onclose,
            title: rsx! {
                {t!("Choose Icon")}
            },
            icon: rsx! {
                Icon { icon: SMILE, size: 14.0, class: "text-fg-muted" }
            },
            class: "w-[480px] h-[40vh]",
            raw_body: true,
            z_index: "z-[60]",
            div { class: "sticky top-0 z-10 bg-surface-raised px-4 pt-3 pb-2 border-b border-edge",
                div { class: "relative",
                    Icon {
                        icon: SEARCH,
                        size: 12.0,
                        class: "absolute left-2 top-1/2 -translate-y-1/2 text-fg-disabled",
                    }
                    input {
                        onmounted: move |event| {
                            if let Some(input) = page::mounted(&event) {
                                page::focus(&input);
                            }
                        },
                        r#type: "text",
                        value: query(),
                        oninput: move |event| query.set(event.value()),
                        placeholder: t!("Search icons..."),
                        class: "w-full bg-surface/50 border border-edge/50 rounded text-xs text-fg-tertiary placeholder-fg-muted pl-7 pr-2 py-1.5 outline-none focus:border-edge-input",
                    }
                }
            }
            div { class: "px-4 py-3 overflow-y-auto flex-1 min-h-0",
                div { class: "flex flex-wrap gap-1",
                    if !hide_none {
                        Tooltip {
                            label: none_label.clone(),
                            draw: {
                                let accent_color = accent_color.clone();
                                move |tip: Vec<Attribute>| rsx! {
                                    button {
                                        r#type: "button",
                                        onclick: move |_| onselect.call(None),
                                        class: none_class,
                                        "aria-label": none_label.clone(),
                                        ..tip,
                                        div {
                                            class: "w-2.5 h-2.5 rounded-full",
                                            background_color: accent_color.clone(),
                                        }
                                    }
                                }
                            },
                        }
                    }
                    for icon in filtered.into_iter().take(drawn) {
                        IconChoice {
                            key: "{icon.name}",
                            is_used: used_icons.contains(&icon.name),
                            is_selected: selected_name == Some(icon.name.as_str()),
                            icon,
                            accent_color: accent_color.clone(),
                            onselect,
                        }
                    }
                }
                if all == AllIcons::Loading {
                    div {
                        class: "text-sm text-fg-disabled text-center py-6",
                        "data-testid": "icon-picker-loading",
                        {t!("Loading icons")}
                    }
                }
                if all == AllIcons::Failed {
                    div {
                        class: "text-sm text-fg-disabled text-center py-6",
                        "data-testid": "icon-picker-failed",
                        {t!("Icons failed to load. Restart Kangentic to try again.")}
                    }
                }
                if matches!(all, AllIcons::Loaded(_)) && has_no_match {
                    div { class: "text-sm text-fg-disabled text-center py-6",
                        {without_tags(&t!("No icons match \"{query}\"", query = query()))}
                    }
                }
            }
        }
    }
}

#[component]
fn IconChoice(
    icon: Rc<CatalogIcon>,
    is_used: bool,
    is_selected: bool,
    accent_color: String,
    onselect: EventHandler<Option<String>>,
) -> Element {
    let reason = t!("Another column uses this icon");
    let class = if is_used {
        "w-8 h-8 rounded flex items-center justify-center border transition-all opacity-30 cursor-not-allowed border-transparent"
    } else if is_selected {
        "w-8 h-8 rounded flex items-center justify-center border transition-all border-white bg-surface-hover"
    } else {
        "w-8 h-8 rounded flex items-center justify-center border transition-all border-transparent text-fg-muted hover:text-fg-secondary hover:bg-surface-raised"
    };
    let style = is_selected.then(|| format!("color: {accent_color}"));
    rsx! {
        Tooltip {
            label: tip_label(is_used, Some(&reason), Some(&icon.label)).to_owned(),
            draw: move |tip: Vec<Attribute>| {
                let name = icon.name.clone();
                rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| onselect.call(Some(name.clone())),
                        disabled: is_used,
                        "aria-pressed": "{is_selected}",
                        class,
                        "aria-label": icon.label.clone(),
                        ..tip,
                        Icon {
                            icon: IconData::from_catalog(icon.classes.clone(), icon.shapes.clone()),
                            size: 16.0,
                            stroke_width: 1.75,
                            style: style.clone(),
                        }
                    }
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str, label: &str) -> Rc<CatalogIcon> {
        Rc::new(CatalogIcon {
            name: name.to_owned(),
            label: label.to_owned(),
            classes: String::new(),
            shapes: String::new(),
        })
    }

    #[test]
    fn a_typed_text_is_looked_for_as_it_is() {
        let icons = [named("arrow-up", "Arrow Up"), named("grid-2x2", "Grid 2x2")];
        let names = |query| -> Vec<String> {
            matching(&icons, query)
                .iter()
                .map(|icon| icon.name.clone())
                .collect()
        };
        assert_eq!(names("  "), ["arrow-up", "grid-2x2"]);
        assert_eq!(names("ARROW"), ["arrow-up"]);
        assert_eq!(names("w u"), ["arrow-up"]);
        assert_eq!(names("w-u"), ["arrow-up"]);
        // The original keeps the spaces around the text.
        assert_eq!(names("arrow "), ["arrow-up"]);
        assert_eq!(names(" arrow"), Vec::<String>::new());
    }
}
