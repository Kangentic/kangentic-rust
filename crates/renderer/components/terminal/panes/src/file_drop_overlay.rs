use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::FILE_DOWN;

use crate::open::FileDrop;

/// Lies over a terminal, and takes files while some are dragged over the window.
#[component]
pub fn FileDropOverlay(drop: FileDrop) -> Element {
    let look = if drop.hovering_overlay {
        "bg-accent/5 ring-2 ring-inset ring-accent/40"
    } else {
        ""
    };
    rsx! {
        div {
            class: "absolute inset-0 z-20 rounded {look}",
            pointer_events: if drop.file_drag_active { "auto" } else { "none" },
            ondragenter: move |event| drop.handle_overlay_drag_enter.call(event),
            ondragleave: move |event| drop.handle_overlay_drag_leave.call(event),
            ondragover: move |event| drop.handle_overlay_drag_over.call(event),
            ondrop: move |event| drop.handle_overlay_drop.call(event),
            if drop.hovering_overlay {
                span { class: "absolute bottom-4 right-3 flex items-center gap-1.5 text-xs text-fg-faint pointer-events-none",
                    Icon { icon: FILE_DOWN, size: 13.0 }
                    {t!("Drop files to insert path")}
                }
            }
        }
    }
}
