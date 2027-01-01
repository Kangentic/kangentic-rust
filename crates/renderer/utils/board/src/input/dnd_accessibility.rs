//! What a screen reader hears while an item is dragged, and what starts a drag.

use kangentic_i18n::t;

/// The pointer has to move this many pixels before a press becomes a drag.
pub const DRAG_START_DISTANCE_PX: f64 = 5.0;

/// The place under the dragged item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragOver {
    /// A place that is not in a sorted list.
    Area,
    /// A place in a sorted list, counted from 0.
    ListItem { index: usize, total: usize },
}

#[must_use]
pub fn drag_started_text() -> String {
    t!("Picked up draggable item.")
}

#[must_use]
pub fn drag_moved_text(over: Option<DragOver>) -> String {
    match over {
        None => t!("Draggable item is no longer over a drop area."),
        Some(DragOver::Area) => t!("Draggable item was moved over a drop area."),
        Some(DragOver::ListItem { index, total }) => t!(
            "Draggable item was moved to position {position} of {total}.",
            position = index + 1,
            total = total
        ),
    }
}

#[must_use]
pub fn drag_dropped_text(over: Option<DragOver>) -> String {
    match over {
        Some(DragOver::ListItem { index, total }) => t!(
            "Draggable item was dropped at position {position} of {total}.",
            position = index + 1,
            total = total
        ),
        None | Some(DragOver::Area) => t!("Draggable item was dropped."),
    }
}

#[must_use]
pub fn drag_cancelled_text() -> String {
    t!("Dragging was cancelled. Draggable item was dropped.")
}

/// Read out when an item that can be dragged gets the focus.
#[must_use]
pub fn drag_instructions() -> String {
    t!(
        "To pick up a draggable item, press the space bar. While dragging, use the arrow keys to move the item. Press space again to drop the item in its new position, or press escape to cancel."
    )
}

/// The `aria-roledescription` of an item in a sorted list.
#[must_use]
pub fn sortable_role_description() -> String {
    t!("sortable", context: "screen reader: an item that can be dragged into a new order")
}
