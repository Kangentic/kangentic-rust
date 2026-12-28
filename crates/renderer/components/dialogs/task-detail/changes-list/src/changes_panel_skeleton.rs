//! What stands in for the Changes panel until it is there: `ChangesPanelSkeleton.tsx`.

use dioxus::prelude::*;

#[component]
pub fn ChangesPanelSkeleton() -> Element {
    // Counted in tenths, so no sum of fractions shows as `0.7000000000000001`.
    let opacities = (0..6).map(|index| f64::from(10 - index) / 10.0);
    let widths = (0..10).map(|index| 60 + index * 13 % 35);
    rsx! {
        div { class: "flex h-full", "data-testid": "changes-panel-skeleton",
            div {
                class: "flex-shrink-0 border-r border-edge p-2 space-y-1.5",
                style: "width:clamp(160px, clamp(220px, 25%, 420px), calc(100% - 244px))",
                for opacity in opacities {
                    div { class: "h-4 rounded bg-surface-hover animate-pulse", style: "opacity:{opacity}" }
                }
            }
            div { class: "flex-1 min-w-0 p-3 space-y-2",
                for width in widths {
                    div { class: "h-3.5 rounded bg-surface-hover animate-pulse", style: "width:{width}%" }
                }
            }
        }
    }
}
