use dioxus::prelude::*;
use kangentic_ui_kit::drag::{DragItemOptions, use_drag_item};

use super::sidebar_drop::UNGROUPED_SPOT_ID;

/// Where the rows without a group would start, while none shows: a dragged project leaves its group here. It is no height
/// itself, so nothing moves before a drag reaches it. The empty row, `children`, opens after it and not in it, because
/// this element is what a drag measures.
#[component]
pub fn UngroupedDropSpot(children: Element) -> Element {
    let spot = use_drag_item(DragItemOptions::target(UNGROUPED_SPOT_ID));
    rsx! {
        div { ..spot.node() }
        {children}
    }
}
