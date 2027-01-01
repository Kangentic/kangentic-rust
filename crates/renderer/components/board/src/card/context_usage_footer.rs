//! The model of an agent, and how full its context window is.

use dioxus::prelude::*;
use kangentic_ui_utils_text::look::progress_color::progress_color;

#[component]
pub fn ContextUsageFooter(
    #[props(into)] model_name: String,
    percent: f64,
    /// False when the agent reports a model and no use of its window.
    #[props(default = true)]
    occupancy_known: bool,
    /// Stands for the percentage while it is not known.
    unknown_label: Option<String>,
    #[props(default = "usage-bar".to_owned())] test_id: String,
    #[props(default)] class: String,
    /// A line above it.
    #[props(default = true)]
    divider: bool,
) -> Element {
    // Adding 0 makes -0 a 0, which JavaScript writes with no sign.
    let clamped = percent.clamp(0.0, 100.0) + 0.0;
    let percent_label = unknown_label
        .filter(|_| !occupancy_known)
        .unwrap_or_else(|| format!("{clamped}%"));
    let spacing = if divider {
        "mt-2 pt-2 border-t border-edge"
    } else {
        "mt-2"
    };
    let share = clamped / 100.0;
    rsx! {
        div {
            class: "{spacing} {class}",
            "data-testid": "{test_id}",
            "data-context-window": if !occupancy_known { "unknown" },
            div { class: "flex items-center justify-between mb-1.5",
                span { class: "text-xs text-fg-faint truncate", "data-testid": "{test_id}-model", {model_name} }
                span { class: "text-xs text-fg-faint", "data-testid": "{test_id}-percent", {percent_label} }
            }
            div { class: "w-full h-1 bg-surface-hover rounded-full overflow-hidden",
                div {
                    class: "h-full w-full origin-left rounded-full transition-[transform,background-color] duration-300",
                    "data-percent": "{clamped}",
                    transform: "scaleX({share})",
                    background_color: progress_color(clamped),
                }
            }
        }
    }
}
