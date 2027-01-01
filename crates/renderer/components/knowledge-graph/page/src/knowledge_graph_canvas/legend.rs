//! The keys of the camera, over the toolbar. What each does is in its tip, and in a text for a screen reader.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::overlays::tooltip::Tooltip;
use kangentic_ui_common::page::ElementRef;

#[component]
fn KeyCap(#[props(into)] name: String) -> Element {
    rsx! {
        kbd { class: "inline-flex h-[19px] min-w-[19px] items-center justify-center rounded-[4px] border border-edge border-b-2 bg-surface px-1 font-sans text-[11px] leading-none text-fg",
            {name}
        }
    }
}

/// Only the keys take the pointer. A drag that starts beside them still turns the map.
#[component]
fn LegendGroup(binding: &'static str, label: String, children: Element) -> Element {
    rsx! {
        Tooltip {
            label: label.clone(),
            test_id: "knowledge-graph-camera-tip",
            describe: false,
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    "data-binding": binding,
                    class: "pointer-events-auto flex cursor-help flex-col items-center gap-[3px]",
                    ..tip,
                    {children.clone()}
                    span { class: "sr-only", {label.clone()} }
                }
            },
        }
    }
}

#[component]
pub(super) fn CameraLegend(element: ElementRef) -> Element {
    rsx! {
        div {
            onmounted: move |event| element.keep(&event),
            "data-testid": "knowledge-graph-camera-hint",
            class: "pointer-events-none absolute bottom-full left-1/2 mb-2 flex w-max -translate-x-1/2 items-center gap-3 rounded-md border border-edge bg-surface-raised/95 px-3 py-2 shadow-xl backdrop-blur",
            LegendGroup { binding: "move", label: t!("Fly Forward and Sideways"),
                KeyCap { name: "W" }
                div { class: "flex gap-[3px]",
                    KeyCap { name: "A" }
                    KeyCap { name: "S" }
                    KeyCap { name: "D" }
                }
            }
            span { class: "h-4 w-px bg-edge/60", "aria-hidden": "true" }
            LegendGroup { binding: "up-and-down", label: t!("Fly Up and Down"),
                div { class: "flex gap-[3px]",
                    KeyCap { name: "Q" }
                    KeyCap { name: "E" }
                }
            }
            span { class: "h-7 w-px bg-edge", "aria-hidden": "true" }
            LegendGroup { binding: "orbit", label: t!("Orbit the Map"),
                KeyCap { name: t!("Drag") }
            }
            LegendGroup { binding: "pan", label: t!("Pan the View"),
                KeyCap { name: t!("Right Drag") }
            }
            LegendGroup { binding: "zoom", label: t!("Zoom In and Out"),
                KeyCap { name: t!("Scroll") }
            }
        }
    }
}
