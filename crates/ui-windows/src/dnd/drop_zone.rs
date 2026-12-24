//! The window under the pointer, and the side of it a dragged window would take.

use serde::{Deserialize, Serialize};

use crate::store::geometry::{ContainerSize, PixelRect, fractional_to_pixels};
use crate::store::types::{FractionalRect, TileTree, WindowMap, WindowState};
use crate::tiling::resolve_layout::{LayoutOptions, resolve_tile_layout};
use crate::tiling::tree_ops::TileInsertSide;

const SIDE_BAND_FRACTION: f64 = 1.0 / 3.0;
/// How far a window moves before it can be put into another.
pub const FREE_MOVE_RADIUS_PX: f64 = 120.0;

/// A window that can be dropped on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CandidatePane {
    pub window_id: String,
    pub z_index: i32,
    pub rect: PixelRect,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DropTarget {
    pub target_window_id: String,
    pub side: TileInsertSide,
    /// What the dragged window would take.
    pub preview_rect: PixelRect,
}

/// Every window but the dragged one that can be seen, with its place.
#[must_use]
pub fn collect_candidate_panes(
    dragged_window_id: &str,
    windows: &WindowMap,
    tile_tree: Option<&TileTree>,
    container: ContainerSize,
    tile_tree_rect: FractionalRect,
) -> Vec<CandidatePane> {
    let rects = tile_tree.map(|tile_tree| {
        let part = fractional_to_pixels(tile_tree_rect, container);
        let size = ContainerSize {
            width: part.width,
            height: part.height,
        };
        let options = LayoutOptions {
            gap_px: 0.0,
            seam_px: 0.0,
            left: part.left,
            top: part.top,
            min_pane: None,
        };
        resolve_tile_layout(tile_tree, size, options).rects
    });
    let rects = rects.unwrap_or_default();
    let floating = windows.values().filter(|window| {
        window.id != dragged_window_id && !rects.contains_key(&window.id) && !window.is_dormant()
    });
    let floating: Vec<CandidatePane> = floating
        .map(|window| {
            let geometry = if window.state == WindowState::Maximized {
                FractionalRect::FULL
            } else {
                window.geometry
            };
            CandidatePane {
                window_id: window.id.clone(),
                z_index: window.z_index,
                rect: fractional_to_pixels(geometry, container),
            }
        })
        .collect();
    let tiled = rects
        .into_iter()
        .filter(|(window_id, _)| window_id != dragged_window_id);
    tiled
        .map(|(window_id, rect)| CandidatePane {
            z_index: windows.get(&window_id).map_or(0, |window| window.z_index),
            window_id,
            rect,
        })
        .chain(floating)
        .collect()
}

fn rect_contains_point(rect: PixelRect, x: f64, y: f64) -> bool {
    x >= rect.left && x <= rect.left + rect.width && y >= rect.top && y <= rect.top + rect.height
}

fn preview_rect_for(pane: PixelRect, side: TileInsertSide) -> PixelRect {
    let (half_width, half_height) = (pane.width / 2.0, pane.height / 2.0);
    match side {
        TileInsertSide::Left => PixelRect {
            width: half_width,
            ..pane
        },
        TileInsertSide::Right => PixelRect {
            left: pane.left + half_width,
            width: half_width,
            ..pane
        },
        TileInsertSide::Top => PixelRect {
            height: half_height,
            ..pane
        },
        TileInsertSide::Bottom => PixelRect {
            top: pane.top + half_height,
            height: half_height,
            ..pane
        },
    }
}

/// The front window under the pointer: its outer thirds are left and right, and the middle is top or bottom.
#[must_use]
pub fn detect_drop_target(
    pointer_x: f64,
    pointer_y: f64,
    candidates: &[CandidatePane],
) -> Option<DropTarget> {
    let under = candidates
        .iter()
        .filter(|candidate| rect_contains_point(candidate.rect, pointer_x, pointer_y));
    // The first of two at the same height.
    let pane = under.reduce(|front, candidate| {
        if candidate.z_index > front.z_index {
            candidate
        } else {
            front
        }
    })?;
    let rect = pane.rect;
    if rect.width <= 0.0 || rect.height <= 0.0 {
        return None;
    }
    let normalized_x = (pointer_x - rect.left) / rect.width;
    let normalized_y = (pointer_y - rect.top) / rect.height;
    let side = if normalized_x < SIDE_BAND_FRACTION {
        TileInsertSide::Left
    } else if normalized_x > 1.0 - SIDE_BAND_FRACTION {
        TileInsertSide::Right
    } else if normalized_y < 0.5 {
        TileInsertSide::Top
    } else {
        TileInsertSide::Bottom
    };
    Some(DropTarget {
        target_window_id: pane.window_id.clone(),
        side,
        preview_rect: preview_rect_for(rect, side),
    })
}

#[must_use]
pub fn has_cleared_free_move(delta_x: f64, delta_y: f64) -> bool {
    delta_x.hypot(delta_y) > FREE_MOVE_RADIUS_PX
}

/// A pointer in the layer, and how far it is from where the drag began.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DragPoint {
    pub x: f64,
    pub y: f64,
    pub delta_x: f64,
    pub delta_y: f64,
}

#[must_use]
pub fn resolve_dock_target(point: DragPoint, candidates: &[CandidatePane]) -> Option<DropTarget> {
    has_cleared_free_move(point.delta_x, point.delta_y)
        .then(|| detect_drop_target(point.x, point.y, candidates))
        .flatten()
}
