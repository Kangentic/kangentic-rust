//! The list a pill of the bar opens: models, effort levels or board profiles.

use dioxus::prelude::*;
use kangentic_i18n::{Piece, pieces, t};
use kangentic_ui_common::list_keys::unique_keys;
use kangentic_ui_common::overlays::popover_position::{
    PopoverOptions, PopoverVertical, use_popover_position,
};
use kangentic_ui_common::page::{ElementRef, use_element_ref, use_escape, use_outside_press};
use kangentic_ui_common::{Portal, Tooltip};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHECK, CHEVRON_DOWN};
use kangentic_ui_utils_board::format::format_tokens::{
    model_alias_group_heading, model_version_section_label,
};

/// What the list opens as: over its pill.
pub(crate) const ABOVE: PopoverOptions = PopoverOptions {
    prefer_vertical: PopoverVertical::Above,
    ..PopoverOptions::FIXED
};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PopoverOption {
    pub value: String,
    pub label: String,
    /// The same model with a context window of a million tokens, which gets a button of its own.
    pub one_million_value: Option<String>,
    /// How large the context window is, for a model with one size.
    pub context_label: Option<String>,
}

/// A name such as `opus` that stands for the newest model of a kind.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AliasPopoverOption {
    pub value: String,
    pub label: String,
    /// The model it stands for now.
    pub target: Option<String>,
    pub title: String,
}

fn check_tone(is_current: bool) -> &'static str {
    if is_current {
        "text-fg-secondary"
    } else {
        "text-transparent"
    }
}

/// A part's name in the page, when the list has one.
fn part_id(test_id: Option<&String>, part: &str) -> Option<String> {
    test_id.map(|test_id| format!("{test_id}-{part}"))
}

#[component]
fn OptionRow(
    option: PopoverOption,
    indent: bool,
    current_value: Option<String>,
    onselect: EventHandler<Option<String>>,
    test_id: Option<String>,
) -> Element {
    let PopoverOption {
        value,
        label,
        one_million_value,
        context_label,
    } = option;
    let is_one_million = one_million_value.is_some() && one_million_value == current_value;
    let tone = check_tone(current_value.as_ref() == Some(&value) || is_one_million);
    let place = if indent {
        "pl-7 pr-3 text-fg-muted"
    } else {
        "px-3 text-fg-secondary"
    };
    let option_id = part_id(test_id.as_ref(), &format!("option-{value}"));
    let context_id = part_id(test_id.as_ref(), &format!("option-context-{value}"));
    let context_label =
        context_label.filter(|label| one_million_value.is_none() && !label.is_empty());
    rsx! {
        div { class: "flex items-center hover:bg-surface-hover/40",
            Tooltip {
                label: value.clone(),
                draw: move |tip: Vec<Attribute>| {
                    let value = value.clone();
                    rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| onselect.call(Some(value.clone())),
                            class: "flex-1 min-w-[180px] py-2 text-sm text-left flex items-center gap-2 whitespace-nowrap {place}",
                            "data-testid": option_id.clone(),
                            ..tip,
                            Icon { icon: CHECK, size: 12.0, class: "flex-shrink-0 {tone}" }
                            span { class: "flex-1 truncate", "{label}" }
                        }
                    }
                },
            }
            if let Some(context_label) = context_label {
                Tooltip {
                    label: t!("{contextLabel} context window", contextLabel = &*context_label),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        span {
                            class: "mr-2 px-1.5 py-0.5 text-[11px] rounded border border-edge text-fg-faint flex-shrink-0",
                            "data-testid": context_id.clone(),
                            ..tip,
                            "{context_label}"
                        }
                    },
                }
            }
            if let Some(value) = one_million_value {
                OneMillionButton { value, is_current: is_one_million, onselect, test_id }
            }
        }
    }
}

#[component]
fn OneMillionButton(
    value: String,
    is_current: bool,
    onselect: EventHandler<Option<String>>,
    test_id: Option<String>,
) -> Element {
    let look = if is_current {
        "border-fg-muted text-fg-secondary"
    } else {
        "border-edge text-fg-muted hover:text-fg-secondary hover:border-fg-faint"
    };
    let option_id = part_id(test_id.as_ref(), &format!("option-1m-{value}"));
    rsx! {
        Tooltip {
            label: value.clone(),
            draw: move |tip: Vec<Attribute>| {
                let value = value.clone();
                rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| onselect.call(Some(value.clone())),
                        class: "mr-2 px-1.5 py-0.5 text-[11px] rounded border flex-shrink-0 transition-colors {look}",
                        "data-testid": option_id.clone(),
                        ..tip,
                        "1M"
                    }
                }
            },
        }
    }
}

#[component]
fn AliasRow(
    option: AliasPopoverOption,
    is_current: bool,
    onselect: EventHandler<Option<String>>,
    test_id: Option<String>,
) -> Element {
    let AliasPopoverOption {
        value,
        label,
        target,
        title,
    } = option;
    let tone = check_tone(is_current);
    let target = target.filter(|target| !target.is_empty());
    let option_id = part_id(test_id.as_ref(), &format!("option-{value}"));
    let target_id = part_id(test_id.as_ref(), &format!("option-target-{value}"));
    rsx! {
        div { class: "flex items-center hover:bg-surface-hover/40",
            Tooltip {
                label: title,
                draw: move |tip: Vec<Attribute>| {
                    let (alias, chosen) = (value.clone(), value.clone());
                    rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| onselect.call(Some(chosen.clone())),
                            class: "flex-1 min-w-[180px] py-2 px-3 text-sm text-left flex items-center gap-2 whitespace-nowrap text-fg-secondary",
                            "data-testid": option_id.clone(),
                            "data-model-alias": alias,
                            ..tip,
                            Icon { icon: CHECK, size: 12.0, class: "flex-shrink-0 {tone}" }
                            span { class: "min-w-14 truncate", "{label}" }
                            if let Some(target) = &target {
                                span { class: "text-fg-faint text-xs truncate", "data-testid": target_id.clone(), "{target}" }
                            }
                        }
                    }
                },
            }
        }
    }
}

/// Goes back to what the column says.
#[component]
fn ClearRow(
    default_value: String,
    default_text: String,
    is_current: bool,
    onselect: EventHandler<Option<String>>,
    test_id: Option<String>,
) -> Element {
    let tone = check_tone(is_current);
    let option_id = part_id(test_id.as_ref(), "option-clear");
    rsx! {
        Tooltip {
            label: default_value,
            draw: move |tip: Vec<Attribute>| {
                let text = t!("Use column default <0>({swimlaneDefaultText})</0>", swimlaneDefaultText = &*default_text);
                rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| onselect.call(None),
                        class: "w-full min-w-[180px] px-3 py-2 text-xs text-fg-faint text-left hover:bg-surface-hover/40 flex items-center gap-2 whitespace-nowrap",
                        "data-testid": option_id.clone(),
                        ..tip,
                        Icon { icon: CHECK, size: 12.0, class: "flex-shrink-0 {tone}" }
                        span { class: "flex-1 truncate",
                            for piece in pieces(&text) {
                                {default_piece(piece)}
                            }
                        }
                    }
                }
            },
        }
    }
}

fn default_piece(piece: Piece) -> Element {
    match piece {
        Piece::Text(text) => rsx! { "{text}" },
        Piece::Element { name, inside } if name == "0" => rsx! {
            span { class: "text-fg-disabled",
                for piece in inside {
                    {default_piece(piece)}
                }
            }
        },
        Piece::Element { inside, .. } => rsx! {
            for piece in inside {
                {default_piece(piece)}
            }
        },
    }
}

/// The rows with a key for each. What an agent or a board file lists can hold a value twice.
fn keyed<Row>(rows: Vec<Row>, value: impl Fn(&Row) -> &str) -> Vec<(String, Row)> {
    let keys = unique_keys(rows.iter().map(value));
    keys.into_iter().zip(rows).collect()
}

#[component]
pub fn ContextBarPopover(
    trigger: ElementRef,
    title: String,
    #[props(default)] alias_options: Vec<AliasPopoverOption>,
    options: Vec<PopoverOption>,
    /// Older versions, behind a row that unfolds them.
    #[props(default)]
    pinned_options: Vec<PopoverOption>,
    #[props(!optional)] current_value: Option<String>,
    /// Unfolds the older versions when the current one is among them.
    #[props(default = true)]
    expand_to_current: bool,
    /// What the column or the project says. With none there is no row that goes back to it.
    #[props(!optional)]
    swimlane_default: Option<String>,
    #[props(default)] swimlane_default_label: Option<String>,
    /// `None` goes back to the default.
    onselect: EventHandler<Option<String>>,
    onclose: EventHandler<()>,
    #[props(into)] test_id: Option<String>,
) -> Element {
    let popover = use_element_ref();
    let mut pinned_expanded = use_signal(|| false);
    use_popover_position(&trigger, &popover, true, ABOVE);
    use_outside_press(true, [&popover, &trigger], move || onclose.call(()));
    use_escape(true, move |event| {
        event.stop_propagation();
        onclose.call(());
    });

    let current_is_demoted = current_value.is_some()
        && pinned_options.iter().any(|option| {
            current_value.as_ref() == Some(&option.value)
                || option.one_million_value == current_value
        });
    let show_pinned = pinned_expanded() || (expand_to_current && current_is_demoted);
    let has_aliases = !alias_options.is_empty();
    let pinned_count = pinned_options.len();
    let group_class = has_aliases.then_some("border-t border-edge mt-1 pt-1");
    let turn = if show_pinned { "" } else { "-rotate-90" };
    let default_text = swimlane_default_label.or_else(|| swimlane_default.clone());
    let content = rsx! {
        if has_aliases {
            div { "data-testid": part_id(test_id.as_ref(), "alias-group"),
                div { class: "px-3 pb-0.5 text-[11px] font-medium text-fg-faint", {model_alias_group_heading()} }
                for (key , option) in keyed(alias_options, |option| &option.value) {
                    AliasRow {
                        key: "{key}",
                        is_current: current_value.as_ref() == Some(&option.value),
                        option,
                        onselect,
                        test_id: test_id.clone(),
                    }
                }
            }
        } else {
            div { class: "px-3 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-fg-faint", "{title}" }
        }
        if !options.is_empty() {
            div { class: group_class,
                for (key , option) in keyed(options, |option| &option.value) {
                    OptionRow {
                        key: "{key}",
                        option,
                        indent: false,
                        current_value: current_value.clone(),
                        onselect,
                        test_id: test_id.clone(),
                    }
                }
            }
        }
        if pinned_count > 0 {
            div { class: "border-t border-edge mt-1 pt-1",
                button {
                    r#type: "button",
                    onclick: move |_| pinned_expanded.toggle(),
                    class: "w-full min-w-[180px] px-3 py-2 text-xs text-fg-faint text-left hover:bg-surface-hover/40 flex items-center gap-1 whitespace-nowrap",
                    "data-testid": part_id(test_id.as_ref(), "pinned-toggle"),
                    Icon { icon: CHEVRON_DOWN, size: 12.0, class: "flex-shrink-0 transition-transform {turn}" }
                    {model_version_section_label(has_aliases)}
                    " ("
                    "{pinned_count}"
                    ")"
                }
                if show_pinned {
                    for (key , option) in keyed(pinned_options, |option| &option.value) {
                        OptionRow {
                            key: "{key}",
                            option,
                            indent: true,
                            current_value: current_value.clone(),
                            onselect,
                            test_id: test_id.clone(),
                        }
                    }
                }
            }
        }
        if let Some(default_value) = swimlane_default {
            div { class: "border-t border-edge mt-1 pt-1",
                ClearRow {
                    default_value,
                    default_text: default_text.unwrap_or_default(),
                    is_current: current_value.is_none(),
                    onselect,
                    test_id: test_id.clone(),
                }
            }
        }
    };
    rsx! {
        Portal {
            draw: move |portal: Vec<Attribute>| {
                let popover = popover.clone();
                rsx! {
                    div {
                        onmounted: move |event| popover.keep(&event),
                        transform_origin: "bottom center",
                        class: "fixed z-50 bg-surface-raised border border-edge rounded-lg shadow-xl py-1 w-max max-w-[420px] max-h-[min(340px,var(--popover-available-height,340px))] overflow-y-auto overlay-popover-in",
                        "data-testid": test_id.clone(),
                        "data-dismissable-layer": "true",
                        ..portal,
                        {content.clone()}
                    }
                }
            },
        }
    }
}
