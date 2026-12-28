//! The edges of the layer a window can be dragged to.

use crate::store::geometry::ContainerSize;
use crate::store::types::{FractionalRect, SnapEdge};

pub const SCREEN_DOCK_EDGE_PX: f64 = 6.0;

/// The edge the pointer is at. The top one wins in a corner.
#[must_use]
pub fn detect_screen_dock_edge(
    pointer_x: f64,
    pointer_y: f64,
    overlay: ContainerSize,
) -> Option<SnapEdge> {
    if pointer_y <= SCREEN_DOCK_EDGE_PX {
        Some(SnapEdge::Maximize)
    } else if pointer_x <= SCREEN_DOCK_EDGE_PX {
        Some(SnapEdge::Left)
    } else if pointer_x >= overlay.width - SCREEN_DOCK_EDGE_PX {
        Some(SnapEdge::Right)
    } else if pointer_y >= overlay.height - SCREEN_DOCK_EDGE_PX {
        Some(SnapEdge::Bottom)
    } else {
        None
    }
}

#[must_use]
pub fn snap_edge_to_geometry(edge: SnapEdge) -> FractionalRect {
    match edge {
        SnapEdge::Left => FractionalRect::new(0.0, 0.0, 0.5, 1.0),
        SnapEdge::Right => FractionalRect::new(0.5, 0.0, 0.5, 1.0),
        SnapEdge::Bottom => FractionalRect::new(0.0, 0.5, 1.0, 0.5),
        SnapEdge::Maximize => FractionalRect::FULL,
    }
}
