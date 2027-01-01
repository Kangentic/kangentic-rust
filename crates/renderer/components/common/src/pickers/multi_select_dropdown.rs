use dioxus::prelude::*;
use indexmap::IndexSet;
use kangentic_i18n::t;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{FUNNEL, X};

use crate::list_keys::unique_keys;
use crate::overlays::overlay_popover::OverlayPopover;
use crate::overlays::popover_position::{PopoverOptions, PreferRight, use_popover_position};
use crate::page::{self, use_element_ref};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MultiSelectOption {
    pub value: String,
    pub label: String,
}

impl From<String> for MultiSelectOption {
    /// An option that shows its own value.
    fn from(value: String) -> Self {
        Self {
            label: value.clone(),
            value,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MultiSelectAlign {
    Left,
    #[default]
    Right,
}

/// A filter of a table's column: a button that opens a list of checkboxes.
#[component]
pub fn MultiSelectDropdown(
    #[props(into)] label: String,
    /// What the button says in place of the label.
    trigger_text: Option<String>,
    /// The part of its test ids that names it. The label in lowercase without one.
    test_id_key: Option<String>,
    #[props(default)] align: MultiSelectAlign,
    options: Vec<MultiSelectOption>,
    selected: IndexSet<String>,
    ontoggle: EventHandler<String>,
    /// Without one, clearing toggles each value that is picked.
    onclear: Option<EventHandler<()>>,
    /// Before the label of each option.
    #[props(default)]
    prefix: String,
) -> Element {
    let mut open = use_signal(|| false);
    let container = use_element_ref();
    let menu = use_element_ref();
    let has_active_filter = !selected.is_empty();
    let test_key = test_id_key.unwrap_or_else(|| label.to_lowercase());
    let prefer_right = match align {
        MultiSelectAlign::Left => PreferRight::No,
        MultiSelectAlign::Right => PreferRight::Yes,
    };
    let options_of_place = PopoverOptions {
        prefer_right,
        ..PopoverOptions::FIXED
    };
    let placement = use_popover_position(&container, &menu, open(), options_of_place);
    page::use_outside_press(open(), [&container, &menu], move || open.set(false));
    let trigger_look = if has_active_filter {
        "text-accent-fg border-accent/50 bg-accent-bg/10"
    } else {
        "text-fg-muted border-edge/50 hover:text-fg hover:bg-surface-hover/40"
    };
    let clear_look = if has_active_filter {
        "text-fg-muted hover:text-fg hover:bg-surface-hover/40"
    } else {
        "text-fg-disabled cursor-default"
    };
    let keys = unique_keys(options.iter().map(|option| option.value.as_str()));
    let picked = selected.clone();
    let clear = move |_| {
        if let Some(onclear) = onclear {
            onclear.call(());
        } else {
            for value in &picked {
                ontoggle.call(value.clone());
            }
        }
    };
    rsx! {
        div { onmounted: move |event| container.keep(&event), class: "relative",
            button {
                r#type: "button",
                onclick: move |_| open.toggle(),
                class: "flex items-center gap-1.5 px-2.5 py-1.5 text-xs border rounded transition-colors whitespace-nowrap {trigger_look}",
                {trigger_text.unwrap_or(label)}
                Icon { icon: FUNNEL, size: 10.0 }
            }
            OverlayPopover {
                open: open(),
                popover: menu,
                portal: true,
                transform_origin: placement.corner_origin(),
                class: "fixed z-[2147483646] w-max min-w-[140px] bg-surface border border-edge rounded-lg shadow-xl",
                "data-testid": "filter-menu-{test_key}",
                {
                    options.into_iter().zip(keys).map(|(option, key)| {
                        let is_checked = selected.contains(&option.value);
                        let test_id = format!("filter-option-{test_key}-{}", option.value);
                        rsx! {
                            label {
                                key: "{key}",
                                "data-testid": test_id,
                                class: "flex items-center gap-2.5 px-3 py-2 text-sm text-fg hover:bg-surface-hover/40 cursor-pointer whitespace-nowrap",
                                input {
                                    r#type: "checkbox",
                                    checked: is_checked,
                                    onchange: move |_| ontoggle.call(option.value.clone()),
                                    class: "accent-accent-emphasis",
                                }
                                {prefix.clone()}
                                {option.label.clone()}
                            }
                        }
                    })
                }
                div { class: "border-t border-edge" }
                button {
                    r#type: "button",
                    onclick: clear,
                    disabled: !has_active_filter,
                    class: "flex items-center gap-1.5 w-full px-3 py-2 text-sm transition-colors {clear_look}",
                    Icon { icon: X, size: 14.0 }
                    {t!("Clear", context: "Action")}
                }
            }
        }
    }
}
