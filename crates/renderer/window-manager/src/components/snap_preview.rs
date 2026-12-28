use dioxus::prelude::*;

use crate::context::use_window_manager;

/// Shows where a dragged window would land. A drag places it without drawing it again.
#[component]
pub fn SnapPreview() -> Element {
    let snap = use_window_manager().snap;
    let element = snap.element().clone();
    use_drop({
        let element = element.clone();
        move || element.set(None)
    });
    rsx! {
        div {
            onmounted: move |event| element.keep(&event),
            "aria-hidden": "true",
            "data-testid": "snap-preview",
            class: "snap-zone-active absolute pointer-events-none rounded-lg border-2 border-accent bg-accent/10",
            display: "none",
            z_index: "2147483000",
            transition: "left 120ms ease-out, top 120ms ease-out, width 120ms ease-out, height 120ms ease-out",
        }
    }
}
