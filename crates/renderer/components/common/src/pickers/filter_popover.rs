use dioxus::prelude::*;
use indexmap::{IndexMap, IndexSet};
use kangentic_i18n::t;
use kangentic_shared_types::AppConfigBacklogPriority;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::X;

use crate::backlog::priority_labels::display_priority_label;
use crate::badges::pill::{Pill, PillSize, one_value};
use crate::list_keys::unique_keys;

const fn pill_class(is_active: bool, colored: bool, full_width: bool) -> &'static str {
    match (full_width, colored, is_active) {
        (false, true, true) => {
            "font-medium cursor-pointer transition-colors bg-surface-hover/60 ring-1 ring-fg-muted"
        }
        (false, true, false) => {
            "font-medium cursor-pointer transition-colors bg-surface-hover/60 hover:bg-surface-hover hover:ring-1 hover:ring-edge"
        }
        (false, false, true) => {
            "font-medium cursor-pointer transition-colors bg-surface-hover text-fg ring-1 ring-fg-muted"
        }
        (false, false, false) => {
            "font-medium cursor-pointer transition-colors bg-surface-hover/60 text-fg-muted hover:bg-surface-hover hover:text-fg hover:ring-1 hover:ring-edge"
        }
        (true, true, true) => {
            "font-medium cursor-pointer transition-colors w-full bg-surface-hover/60 ring-1 ring-fg-muted"
        }
        (true, true, false) => {
            "font-medium cursor-pointer transition-colors w-full bg-surface-hover/60 hover:bg-surface-hover hover:ring-1 hover:ring-edge"
        }
        (true, false, true) => {
            "font-medium cursor-pointer transition-colors w-full bg-surface-hover text-fg ring-1 ring-fg-muted"
        }
        (true, false, false) => {
            "font-medium cursor-pointer transition-colors w-full bg-surface-hover/60 text-fg-muted hover:bg-surface-hover hover:text-fg hover:ring-1 hover:ring-edge"
        }
    }
}

/// What the Filter button opens: the priorities and the labels to filter by.
#[component]
pub fn FilterPopover(
    priorities: Vec<AppConfigBacklogPriority>,
    /// The places of the picked ones in `priorities`.
    priority_filters: IndexSet<usize>,
    ontogglepriority: EventHandler<usize>,
    all_labels: Vec<String>,
    label_colors: IndexMap<String, String>,
    label_filters: IndexSet<String>,
    ontogglelabel: EventHandler<String>,
    onclearall: EventHandler<()>,
    has_active_filters: bool,
) -> Element {
    let label_keys = unique_keys(all_labels.iter().map(String::as_str));
    rsx! {
        div { class: "px-3 py-1 text-[11px] font-semibold uppercase tracking-wider text-fg-faint",
            {t!("Priority")}
        }
        div { class: "flex flex-wrap gap-1.5 px-3 py-1.5",
            for (index , priority) in priorities.into_iter().enumerate() {
                {
                    let is_active = priority_filters.contains(&index);
                    // The first one is none at all.
                    let is_colored = index != 0;
                    rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| ontogglepriority.call(index),
                            "aria-pressed": "{is_active}",
                            "data-testid": "filter-priority",
                            "data-priority": "{index}",
                            Pill {
                                size: PillSize::Sm,
                                class: pill_class(is_active, is_colored, false),
                                style: is_colored.then(|| format!("color:{}", one_value(&priority.color))),
                                {display_priority_label(&priority.label)}
                            }
                        }
                    }
                }
            }
        }
        if !all_labels.is_empty() {
            div { class: "my-1.5 border-t border-edge" }
            div { class: "px-3 py-1 text-[11px] font-semibold uppercase tracking-wider text-fg-faint",
                {t!("Labels")}
            }
            div { class: "grid grid-cols-2 gap-1.5 px-3 py-1.5",
                {
                    all_labels.into_iter().zip(label_keys).map(|(label, key)| {
                        let color = label_colors.get(&label).filter(|color| !color.is_empty());
                        let is_active = label_filters.contains(&label);
                        let toggled = label.clone();
                        rsx! {
                            button {
                                key: "{key}",
                                r#type: "button",
                                onclick: move |_| ontogglelabel.call(toggled.clone()),
                                class: "flex items-center justify-center",
                                "aria-pressed": "{is_active}",
                                "data-testid": "filter-label",
                                "data-label": label.clone(),
                                Pill {
                                    size: PillSize::Sm,
                                    class: pill_class(is_active, color.is_some(), true),
                                    style: color.map(|color| format!("color:{}", one_value(color))),
                                    {label.clone()}
                                }
                            }
                        }
                    })
                }
            }
        }
        if has_active_filters {
            div { class: "mx-2 my-1.5 border-t border-edge" }
            button {
                r#type: "button",
                onclick: move |_| onclearall.call(()),
                class: "w-full px-3 py-1.5 text-xs leading-none text-fg-secondary hover:text-fg text-left hover:bg-surface-hover/30 flex items-center gap-1.5 cursor-pointer transition-colors",
                Icon { icon: X, size: 12.0 }
                {t!("Clear all filters")}
            }
        }
    }
}
