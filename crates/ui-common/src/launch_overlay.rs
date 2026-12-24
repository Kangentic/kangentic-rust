use dioxus::prelude::*;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::LOADER_CIRCLE;

use crate::outside::use_outside;

/// Covers a terminal in its own colors until its agent has started.
#[component]
pub fn LaunchOverlay(#[props(into)] label: String) -> Element {
    let colors = use_outside().terminal_colors();
    rsx! {
        div {
            "data-testid": "launch-overlay",
            class: "absolute inset-0 z-10 flex items-center justify-center",
            style: "background-color:{colors.background}",
            span {
                class: "flex items-center gap-2 text-sm",
                style: "color:{colors.foreground};opacity:0.7",
                Icon { icon: LOADER_CIRCLE, size: 14.0, class: "animate-spin" }
                {label}
            }
        }
    }
}
