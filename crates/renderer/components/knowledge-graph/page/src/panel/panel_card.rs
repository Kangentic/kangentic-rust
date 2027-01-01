//! What the cards on the left of the map are made of: `panel-card.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::overlays::tooltip::Tooltip;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHEVRON_DOWN, CHEVRON_RIGHT, SETTINGS};

use crate::panel::panel_row::InfoHint;

/// The name of a group in a card.
#[component]
pub fn GroupLabel(label: String, hint: Option<String>) -> Element {
    rsx! {
        div { class: "mb-1.5 flex items-center gap-1.5 text-[11px] font-semibold uppercase tracking-wide text-fg-muted",
            span { {label.clone()} }
            if let Some(hint) = hint.filter(|hint| !hint.is_empty()) {
                InfoHint { about: label, text: hint }
            }
        }
    }
}

/// The way to Settings > Knowledge Graph.
#[component]
pub fn OpenSettingsButton(onclick: EventHandler<()>, test_id: &'static str) -> Element {
    rsx! {
        Tooltip {
            label: t!("Change the sources, the model and the agent, or rebuild the index, in Settings > Knowledge Graph"),
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onclick: move |_| onclick.call(()),
                    class: "flex h-8 w-full items-center justify-center gap-1.5 rounded-md border border-edge-input bg-surface-control text-xs font-medium text-fg-secondary transition-colors hover:border-accent/50 hover:bg-accent/10 hover:text-fg cursor-pointer",
                    "data-testid": test_id,
                    ..tip,
                    Icon { icon: SETTINGS, size: 13.0, "aria-hidden": "true" }
                    {t!("Open Settings")}
                }
            },
        }
    }
}

/// A card on the map. Nothing in one may be clipped, so it never gets an `overflow`.
pub const CARD_CLASS: &str =
    "flex-shrink-0 rounded-lg border border-edge bg-surface-raised/80 backdrop-blur-md shadow-xl";

/// Where the body of a card appears.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SectionOpens {
    #[default]
    Down,
    /// Beside the card.
    Side,
}

/// The line of a card that opens and closes it.
#[component]
pub fn SectionHeader(
    icon: Element,
    label: String,
    collapsed: bool,
    ontoggle: EventHandler<()>,
    test_id: &'static str,
    #[props(default)] opens: SectionOpens,
) -> Element {
    let is_side = opens == SectionOpens::Side;
    rsx! {
        button {
            r#type: "button",
            onclick: move |_| ontoggle.call(()),
            class: if is_side && !collapsed { "flex w-full items-center gap-2 rounded-[7px] px-3 py-2 text-xs font-semibold transition-colors cursor-pointer bg-surface-hover text-fg" } else { "flex w-full items-center gap-2 rounded-[7px] px-3 py-2 text-xs font-semibold transition-colors cursor-pointer text-fg-secondary hover:text-fg" },
            "aria-expanded": if collapsed { "false" } else { "true" },
            "data-testid": test_id,
            {icon}
            span { class: "flex-1 text-left", {label} }
            if is_side {
                Icon { icon: CHEVRON_RIGHT, size: 13.0, "aria-hidden": "true" }
            } else {
                Icon {
                    icon: CHEVRON_DOWN,
                    size: 13.0,
                    "aria-hidden": "true",
                    class: if collapsed { "transition-transform -rotate-90" } else { "transition-transform " },
                }
            }
        }
    }
}
