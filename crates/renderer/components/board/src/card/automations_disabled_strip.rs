//! The strip of a task whose column automations are paused.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::Tooltip;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::BAN;

use crate::card::card_strip::{CardDensity, CardStrip, card_strip_bleed_class};

/// What the strip says, and what its tip adds: `useAutomationsPausedText`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationsPausedText {
    pub label: String,
    pub tip: String,
}

#[must_use]
pub fn automations_paused_text() -> AutomationsPausedText {
    AutomationsPausedText {
        label: t!("Automations paused"),
        tip: t!("Column automations don't run for this task. Resume them from the card's menu."),
    }
}

#[component]
pub fn AutomationsDisabledGlyph() -> Element {
    rsx! {
        Icon { icon: BAN, size: 12.0, class: "shrink-0" }
    }
}

#[component]
pub fn AutomationsDisabledCardStrip(#[props(into)] test_id: String) -> Element {
    let AutomationsPausedText { label, tip } = automations_paused_text();
    rsx! {
        Tooltip {
            label: tip,
            draw: move |tip: Vec<Attribute>| rsx! {
                CardStrip { "data-testid": test_id.clone(), attributes: tip,
                    span { class: "inline-flex items-center gap-[5px] text-xs text-fg-muted min-w-0",
                        AutomationsDisabledGlyph {}
                        span { class: "truncate", {label.clone()} }
                    }
                }
            },
        }
    }
}

#[component]
pub fn AutomationsDisabledStrip(density: CardDensity) -> Element {
    rsx! {
        div { class: card_strip_bleed_class(&density),
            AutomationsDisabledCardStrip { test_id: "task-card-automations-disabled" }
        }
    }
}
