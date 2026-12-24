use dioxus::prelude::*;

use crate::dnd::use_window_resize::ResizeDirection;

/// Each edge and each corner, and its class. The corners come last, so they lie over the edges.
const HANDLES: [(ResizeDirection, &str); 8] = [
    (
        ResizeDirection::N,
        "absolute z-20 top-0 left-0 right-0 h-1.5 cursor-ns-resize",
    ),
    (
        ResizeDirection::S,
        "absolute z-20 bottom-0 left-0 right-0 h-1.5 cursor-ns-resize",
    ),
    (
        ResizeDirection::W,
        "absolute z-20 left-0 top-0 bottom-0 w-1.5 cursor-ew-resize",
    ),
    (
        ResizeDirection::E,
        "absolute z-20 right-0 top-0 bottom-0 w-1.5 cursor-ew-resize",
    ),
    (
        ResizeDirection::Nw,
        "absolute z-20 top-0 left-0 w-3 h-3 cursor-nwse-resize",
    ),
    (
        ResizeDirection::Ne,
        "absolute z-20 top-0 right-0 w-3 h-3 cursor-nesw-resize",
    ),
    (
        ResizeDirection::Sw,
        "absolute z-20 bottom-0 left-0 w-3 h-3 cursor-nesw-resize",
    ),
    (
        ResizeDirection::Se,
        "absolute z-20 bottom-0 right-0 w-3 h-3 cursor-nwse-resize",
    ),
];

/// The strips along a window's edges that resize it.
#[component]
pub fn WindowResizeHandles(
    window_id: String,
    onpress: EventHandler<(ResizeDirection, PointerEvent)>,
) -> Element {
    rsx! {
        for (direction, class) in HANDLES {
            div {
                key: "{direction.as_str()}",
                "data-testid": "window-resize-{window_id}-{direction.as_str()}",
                class,
                onpointerdown: move |event| onpress.call((direction, event)),
            }
        }
    }
}
