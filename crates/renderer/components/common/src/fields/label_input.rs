use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::X;

use crate::Tooltip;
use crate::badges::pill::{Pill, PillSize, tinted_pill_style};
use crate::list_keys::unique_keys;
use crate::overlays::overlay_popover::OverlayPopover;
use crate::overlays::popover_position::{PopoverOptions, use_popover_position};
use crate::overlays::portal::Draw;
use crate::page::{self, use_element_ref};

/// The labels that match what is typed and are not picked.
fn suggestions(
    typed: &str,
    all: &[String],
    picked: &[String],
    read_as: impl Fn(&str) -> String,
) -> Vec<String> {
    let query = typed.to_lowercase();
    let query = js::trim(&query);
    let matches =
        |label: &&String| read_as(label).to_lowercase().contains(query) && !picked.contains(label);
    all.iter().filter(matches).cloned().collect()
}

/// The value a typed text stands for. Without `allow_custom` it has to be a known one: by its whole name, or
/// because no other matches.
fn value_for_typed(
    typed: &str,
    allow_custom: bool,
    all: &[String],
    picked: &[String],
    read_as: impl Fn(&str) -> String,
) -> Option<String> {
    let trimmed = js::trim(typed);
    if trimmed.is_empty() {
        return None;
    }
    if allow_custom {
        return Some(trimmed.to_owned());
    }
    let key = trimmed.to_lowercase();
    let is_named = |candidate: &&String| {
        read_as(candidate).to_lowercase() == key && !picked.contains(candidate)
    };
    all.iter().find(is_named).cloned().or_else(|| {
        match suggestions(typed, all, picked, &read_as).as_slice() {
            [only] => Some(only.clone()),
            _ => None,
        }
    })
}

/// A field of labels: type one, or pick one that is in use.
#[component]
pub fn LabelInput(
    labels: Vec<String>,
    onchange: EventHandler<Vec<String>>,
    label_colors: IndexMap<String, String>,
    all_existing_labels: Vec<String>,
    test_id: Option<String>,
    /// How a value reads. As it is without one.
    #[props(into)]
    display_value: Option<Draw<String, String>>,
    /// What a chip shows in place of the text, and a suggestion before it.
    #[props(into)]
    render_leading: Option<Draw<String, Option<Element>>>,
    /// Whether a text that is no known label becomes one.
    #[props(default = true)]
    allow_custom: bool,
    placeholder: Option<String>,
    aria_label: Option<String>,
) -> Element {
    let mut typed = use_signal(String::new);
    let mut shows_suggestions = use_signal(|| false);
    let input = use_element_ref();
    let container = use_element_ref();
    let suggestions_ref = use_element_ref();
    let read_as = move |value: &str| match &display_value {
        Some(display_value) => display_value.with(value.to_owned()),
        None => value.to_owned(),
    };
    let leading_of = |value: &str| {
        let leading = render_leading.as_ref();
        leading.and_then(|leading| leading.with(value.to_owned()))
    };
    let filtered = suggestions(&typed.read(), &all_existing_labels, &labels, &read_as);
    let is_open = shows_suggestions() && !filtered.is_empty();
    let placement = use_popover_position(
        &container,
        &suggestions_ref,
        is_open,
        PopoverOptions::UNDER_FIELD,
    );
    let list = suggestions_ref.clone();
    page::use_outside_press(
        shows_suggestions(),
        [&suggestions_ref, &container],
        move || {
            // As in the original, a press changes nothing while there is no list to close.
            if list.get().is_some_and(|list| list.is_connected()) {
                shows_suggestions.set(false);
            }
        },
    );

    let add_label = {
        let (labels, input) = (labels.clone(), input.clone());
        use_callback(move |label: String| {
            let label = js::trim(&label).to_owned();
            if !label.is_empty() && !labels.contains(&label) {
                onchange.call(labels.iter().cloned().chain([label]).collect());
            }
            typed.set(String::new());
            shows_suggestions.set(false);
            if let Some(input) = input.get() {
                page::focus(&input);
            }
        })
    };
    // `true` clears a text that stands for nothing, and `false` keeps it and shows what would match.
    let add_typed = {
        let (labels, all, read_as) = (labels.clone(), all_existing_labels.clone(), read_as.clone());
        use_callback(move |clears: bool| {
            let text = typed.peek().clone();
            match value_for_typed(&text, allow_custom, &all, &labels, &read_as) {
                Some(value) => add_label.call(value),
                None if clears => typed.set(String::new()),
                None => shows_suggestions.set(true),
            }
        })
    };
    let remove_label = {
        let labels = labels.clone();
        use_callback(move |label: String| {
            onchange.call(
                labels
                    .iter()
                    .filter(|existing| **existing != label)
                    .cloned()
                    .collect(),
            );
        })
    };
    let has_typed = move || !js::trim(&typed.peek()).is_empty();
    let last = labels.last().cloned();
    let keydown = move |event: KeyboardEvent| match event.key() {
        Key::Enter => {
            event.prevent_default();
            if has_typed() {
                add_typed.call(false);
            }
        }
        Key::Character(text) if text == "," => {
            event.prevent_default();
            if has_typed() {
                add_typed.call(false);
            }
        }
        Key::Backspace if typed.peek().is_empty() => {
            if let Some(last) = last.clone() {
                remove_label.call(last);
            }
        }
        Key::Escape if shows_suggestions() => {
            page::stop(&event);
            shows_suggestions.set(false);
        }
        _ => {}
    };
    let hint = if labels.is_empty() {
        placeholder.unwrap_or_else(|| t!("Type to add..."))
    } else {
        String::new()
    };
    let chip_test_id = test_id
        .as_ref()
        .filter(|test_id| !test_id.is_empty())
        .map(|test_id| format!("{test_id}-chip"));
    let input_kept = input.clone();
    let chip_keys = unique_keys(labels.iter().map(String::as_str));
    rsx! {
        div { class: "relative",
            div {
                onmounted: move |event| container.keep(&event),
                class: "flex flex-wrap items-center gap-1 bg-surface-control border border-edge-input rounded px-2 py-1 min-h-[34px] focus-within:border-accent",
                for (key, label) in chip_keys.into_iter().zip(labels) {
                    LabelChip {
                        key: "{key}",
                        text: read_as(&label),
                        leading: leading_of(&label),
                        color: label_colors.get(&label).filter(|color| !color.is_empty()).cloned(),
                        test_id: chip_test_id.clone(),
                        onremove: remove_label,
                        label,
                    }
                }
                input {
                    onmounted: move |event| input_kept.keep(&event),
                    r#type: "text",
                    value: typed(),
                    oninput: move |event| {
                        typed.set(event.value());
                        shows_suggestions.set(true);
                    },
                    onfocusin: move |_| shows_suggestions.set(true),
                    onfocusout: move |_| {
                        if has_typed() {
                            add_typed.call(true);
                        }
                    },
                    onkeydown: keydown,
                    placeholder: hint,
                    "aria-label": aria_label,
                    class: "flex-1 min-w-[80px] bg-transparent text-sm text-fg placeholder-fg-faint outline-none py-0.5",
                    "data-testid": test_id,
                }
            }
            OverlayPopover {
                open: is_open,
                popover: suggestions_ref,
                portal: true,
                transform_origin: placement.center_origin(),
                class: "fixed z-[2147483646] bg-surface-raised border border-edge rounded-lg shadow-xl py-1 max-h-[150px] overflow-y-auto",
                "data-testid": "label-suggestions",
                for suggestion in filtered {
                    {
                        let leading = leading_of(&suggestion);
                        let text = read_as(&suggestion);
                        rsx! {
                            button {
                                r#type: "button",
                                onmousedown: move |event| event.prevent_default(),
                                onclick: move |_| add_label.call(suggestion.clone()),
                                class: "flex w-full items-center gap-2 px-3 py-1.5 text-xs text-fg-secondary text-left hover:bg-surface-hover/40",
                                "data-testid": "label-suggestion",
                                {leading}
                                {text}
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn LabelChip(
    label: String,
    text: String,
    leading: Option<Element>,
    color: Option<String>,
    test_id: Option<String>,
    onremove: EventHandler<String>,
) -> Element {
    let class = if color.is_some() {
        "font-medium border"
    } else {
        "bg-surface-raised text-fg-secondary font-medium border border-edge-input"
    };
    let style = color.as_deref().map(tinted_pill_style);
    // A chip that shows its text has no tooltip.
    let tip_text = if leading.is_some() {
        text.clone()
    } else {
        String::new()
    };
    rsx! {
        Tooltip {
            label: tip_text,
            describe: false,
            draw: move |tip: Vec<Attribute>| {
                let removed = label.clone();
                rsx! {
                    Pill {
                        size: PillSize::Sm,
                        class,
                        style: style.clone(),
                        "data-testid": test_id.clone(),
                        "data-value": label.clone(),
                        attributes: tip,
                        if let Some(leading) = leading.clone() {
                            {leading}
                        } else {
                            {text.clone()}
                        }
                        button {
                            r#type: "button",
                            onclick: move |_| onremove.call(removed.clone()),
                            class: "ml-px flex items-center justify-center rounded-full hover:bg-black/20 p-0.5 opacity-60 hover:opacity-100 transition-opacity",
                            "aria-label": t!("Remove {text}", text = text.as_str()),
                            Icon { icon: X, size: 12.0 }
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

    fn all() -> Vec<String> {
        ["claude", "codex", "cursor"].map(str::to_owned).to_vec()
    }

    fn name(value: &str) -> String {
        if value == "claude" {
            "Claude Code".to_owned()
        } else {
            value.to_owned()
        }
    }

    #[test]
    fn a_suggestion_matches_what_it_reads_as() {
        assert_eq!(suggestions(" CODE", &all(), &[], name), ["claude", "codex"]);
        assert_eq!(
            suggestions("code", &all(), &["codex".to_owned()], name),
            ["claude"]
        );
        assert_eq!(
            suggestions("", &all(), &["codex".to_owned()], name),
            ["claude", "cursor"]
        );
    }

    #[test]
    fn a_typed_text_stands_for_a_known_value() {
        let value = |typed: &str, custom| value_for_typed(typed, custom, &all(), &[], name);
        assert_eq!(value("  new one ", true).as_deref(), Some("new one"));
        assert_eq!(value("  ", true), None);
        assert_eq!(value("claude code", false).as_deref(), Some("claude"));
        assert_eq!(value("curs", false).as_deref(), Some("cursor"));
        assert_eq!(value("code", false), None);
    }
}
