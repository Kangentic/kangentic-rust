use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::Tooltip;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::GRID_2X_2;

use super::floating_pill_classes::{PILL_CLASS, TOP_PILL_HEIGHT};

#[component]
pub fn PillDivider() -> Element {
    rsx! {
        span { class: "mx-0.5 h-4 w-px flex-shrink-0 bg-edge", "aria-hidden": "true" }
    }
}

/// The two pills at the top of the canvas.
#[component]
pub fn FloatingRow(left: Element, right: Option<Element>) -> Element {
    rsx! {
        div { class: "pointer-events-none absolute inset-x-3 top-3 z-20 flex items-start justify-between gap-2",
            div { class: "min-w-0", {left} }
            if let Some(right) = right {
                div { class: "{PILL_CLASS} {TOP_PILL_HEIGHT} flex-shrink-0", "data-testid": "artifacts-view-corner", {right} }
            }
        }
    }
}

/// The pill of the open artifact, which starts with the way back to all of them.
#[component]
pub fn ArtifactPill(onback: EventHandler<()>, children: Element) -> Element {
    rsx! {
        div { class: "{PILL_CLASS} {TOP_PILL_HEIGHT}", "data-testid": "artifact-pill",
            Tooltip {
                label: t!("All artifacts"),
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| onback.call(()),
                        "aria-label": t!("Back to all artifacts"),
                        class: "flex-shrink-0 rounded p-1.5 text-fg-muted transition-colors hover:bg-surface-hover hover:text-fg",
                        "data-testid": "artifacts-view-back",
                        ..tip,
                        Icon { icon: GRID_2X_2, size: 14.0 }
                    }
                },
            }
            PillDivider {}
            {children}
        }
    }
}
