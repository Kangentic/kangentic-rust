//! The sign of a session with a context of its own.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::SPLIT;

use crate::Tooltip;

/// The icon alone. `explained` gives it a name and a tooltip, for where nothing beside it says what it is.
#[component]
pub fn IsolatedIcon(
    size: f64,
    #[props(default)] explained: bool,
    /// In the color of the text around it.
    #[props(default)]
    inherit_tone: bool,
    #[props(default)] class: String,
) -> Element {
    let tone = if inherit_tone {
        "flex-shrink-0"
    } else {
        "flex-shrink-0 text-fg-muted"
    };
    let tone = joined(tone, &class);
    if !explained {
        return rsx! {
            Icon { icon: SPLIT, size, class: tone, "data-testid": "isolated-icon" }
        };
    }
    let label = t!("Isolated session");
    rsx! {
        Tooltip { label: label.clone(), draw: move |tip: Vec<Attribute>| rsx! {
            span {
                role: "img",
                "aria-label": label.clone(),
                class: "inline-flex {tone}",
                "data-testid": "isolated-icon",
                ..tip,
                Icon { icon: SPLIT, size }
            }
        } }
    }
}

/// The icon and its word.
#[component]
pub fn IsolatedBadge(
    #[props(default)] class: String,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let class = joined(
        "inline-flex items-center gap-1 text-[11px] text-accent-fg bg-surface-hover/60 border border-edge/50 rounded px-1.5 py-0.5 leading-none flex-shrink-0",
        &class,
    );
    rsx! {
        Tooltip {
            label: t!("Its own context, separate from the main conversation"),
            draw: move |tip: Vec<Attribute>| rsx! {
                span { class: class.clone(), ..attributes.clone(), ..tip,
                    IsolatedIcon { size: 11.0 }
                    {t!("Isolated")}
                }
            },
        }
    }
}

fn joined(own: &str, given: &str) -> String {
    if given.is_empty() {
        own.to_owned()
    } else {
        format!("{own} {given}")
    }
}
