use dioxus::prelude::*;
use indexmap::{IndexMap, IndexSet};
use kangentic_i18n::t;
use kangentic_shared_types::AppConfigBacklogPriority;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{FUNNEL, SEARCH, X};

use crate::Tooltip;
use crate::badges::count_badge::CountBadge;
use crate::overlays::overlay_popover::OverlayPopover;
use crate::page::{self, ElementRef, use_element_ref};
use crate::pickers::filter_popover::FilterPopover;

/// The classes that shrink a control of a toolbar step by step: `ToolbarControlCollapse`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ToolbarControlCollapse {
    pub button: &'static str,
    pub label: &'static str,
    /// The button while it shows a count.
    pub button_with_count: Option<&'static str>,
}

/// The search field and the Filter button of the board's and the backlog's toolbar.
#[component]
pub fn ToolbarSearchFilter(
    search_value: String,
    onsearchchange: EventHandler<String>,
    #[props(into)] search_placeholder: String,
    search_input: Option<ElementRef>,
    #[props(into)] search_test_id: String,
    #[props(into)] search_clear_test_id: String,
    #[props(into)] filter_test_id: String,
    priorities: Vec<AppConfigBacklogPriority>,
    priority_filters: IndexSet<usize>,
    ontogglepriority: EventHandler<usize>,
    all_labels: Vec<String>,
    label_colors: IndexMap<String, String>,
    label_filters: IndexSet<String>,
    ontogglelabel: EventHandler<String>,
    onclearfilters: EventHandler<()>,
    filter_collapse: Option<ToolbarControlCollapse>,
    /// The step hides the button's word, so its tooltip says it.
    #[props(default)]
    filter_label_hidden: bool,
) -> Element {
    let mut shows_filter = use_signal(|| false);
    let filter_button = use_element_ref();
    let filter_popover = use_element_ref();
    let count = priority_filters.len() + label_filters.len();
    let has_active_filters = count > 0;
    let sizing = filter_collapse.map_or("px-3", |collapse| {
        collapse
            .button_with_count
            .filter(|sizing| has_active_filters && !sizing.is_empty())
            .unwrap_or(collapse.button)
    });
    page::use_outside_press(
        shows_filter(),
        [&filter_popover, &filter_button],
        move || shows_filter.set(false),
    );
    let look = if has_active_filters {
        "text-accent-fg border-accent/50 bg-accent-bg/10"
    } else {
        "text-fg-muted hover:text-fg border-edge/50 hover:bg-surface-hover/40"
    };
    let button_class = format!(
        "flex items-center gap-1.5 py-1.5 text-sm border rounded transition-colors {sizing} {look}"
    );
    let button_test_id = filter_test_id.clone();
    let room = if search_value.is_empty() {
        "pr-2.5"
    } else {
        "pr-8"
    };
    rsx! {
        div { class: "flex items-center gap-2 flex-1 min-w-0",
            div { class: "relative flex-1 min-w-0 max-w-[21rem]", "data-toolbar-search": "",
                Icon { icon: SEARCH, size: 14.0, class: "absolute left-2.5 top-1/2 -translate-y-1/2 text-fg-disabled" }
                input {
                    onmounted: move |event| {
                        if let Some(search_input) = &search_input {
                            search_input.keep(&event);
                        }
                    },
                    r#type: "text",
                    value: search_value.clone(),
                    oninput: move |event| onsearchchange.call(event.value()),
                    placeholder: search_placeholder.clone(),
                    class: "w-full min-w-0 bg-surface/50 border border-edge/50 rounded-md text-sm text-fg placeholder-fg-muted pl-8 py-1.5 outline-none focus:border-edge-input {room}",
                    "data-testid": search_test_id,
                    "aria-label": search_placeholder,
                }
                if !search_value.is_empty() {
                    button {
                        r#type: "button",
                        onclick: move |_| onsearchchange.call(String::new()),
                        class: "absolute right-2 top-1/2 -translate-y-1/2 text-fg-disabled hover:text-fg-muted transition-colors",
                        "aria-label": t!("Clear search"),
                        "data-testid": search_clear_test_id,
                        Icon { icon: X, size: 14.0 }
                    }
                }
            }
            div { class: "relative shrink-0",
                Tooltip {
                    label: if filter_label_hidden { t!("Filter") } else { String::new() },
                    enabled: !shows_filter(),
                    draw: move |tip: Vec<Attribute>| {
                        let filter_button = filter_button.clone();
                        rsx! {
                            button {
                                onmounted: move |event| filter_button.keep(&event),
                                r#type: "button",
                                onclick: move |_| shows_filter.toggle(),
                                "aria-label": t!("Filter"),
                                class: button_class.clone(),
                                "data-testid": button_test_id.clone(),
                                ..tip,
                                Icon { icon: FUNNEL, size: 14.0, class: "shrink-0" }
                                span { class: filter_collapse.map(|collapse| collapse.label), {t!("Filter")} }
                                if has_active_filters {
                                    CountBadge { count, test_id: "{button_test_id}-count" }
                                }
                            }
                        }
                    },
                }
                OverlayPopover {
                    open: shows_filter(),
                    popover: filter_popover,
                    transform_origin: "top right",
                    "data-testid": "{filter_test_id}-popover",
                    class: "absolute right-0 top-full mt-1 z-50 bg-surface-raised border border-edge rounded-lg shadow-xl py-2 w-[260px] max-h-[380px] overflow-y-auto",
                    FilterPopover {
                        priorities,
                        priority_filters,
                        ontogglepriority,
                        all_labels,
                        label_colors,
                        label_filters,
                        ontogglelabel,
                        onclearall: onclearfilters,
                        has_active_filters,
                    }
                }
            }
        }
    }
}
