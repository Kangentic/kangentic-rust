//! A name on the left and its value on the right: `PanelRow.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::overlays::tooltip::Tooltip;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::INFO;

/// The info button after a name. What it knows is in its tip.
#[component]
pub fn InfoHint(about: String, text: String) -> Element {
    let name = t!("About {about}", about = about);
    rsx! {
        Tooltip {
            label: text,
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    "aria-label": name.clone(),
                    class: "inline-flex flex-shrink-0 rounded text-fg-faint hover:text-fg-muted transition-colors focus:outline-none focus-visible:ring-1 focus-visible:ring-accent cursor-help",
                    ..tip,
                    Icon { icon: INFO, size: 11.0, "aria-hidden": "true" }
                }
            },
        }
    }
}

#[component]
pub fn PanelRow(
    label: String,
    value: String,
    hint: Option<String>,
    /// Its digits stand under each other.
    #[props(default)]
    numeric: bool,
) -> Element {
    // The original can color the value too, and nothing of it does.
    let number_class = if numeric { "tabular-nums" } else { "" };
    rsx! {
        div { class: "flex items-baseline justify-between gap-3 py-1",
            dt { class: "flex flex-shrink-0 items-center gap-1.5 text-[11px] text-fg-muted",
                span { {label.clone()} }
                if let Some(hint) = hint.filter(|hint| !hint.is_empty()) {
                    InfoHint { about: label, text: hint }
                }
            }
            dd { class: "min-w-0 truncate text-right text-xs font-medium {number_class} text-fg", {value} }
        }
    }
}
