//! Where each pane and each seam of a tile tree is, in pixels.

use indexmap::IndexMap;
use serde::Serialize;

use super::tree_ops::sum;
use crate::store::geometry::{ContainerSize, PixelRect, max, or_one};
use crate::store::types::{SplitDirection, TileNode, TileSplit, TileTree};

pub const TILE_GAP_PX: f64 = 0.0;

/// The line between two neighbors of a split.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TileSeam {
    pub split_id: String,
    /// The neighbor before it.
    pub index: usize,
    pub direction: SplitDirection,
    pub rect: PixelRect,
    /// The two neighbors together.
    pub bounds: PixelRect,
}

impl TileSeam {
    /// Names it among the seams of its layout.
    #[must_use]
    pub fn key(&self) -> String {
        format!("{}:{}", self.split_id, self.index)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct TileLayout {
    /// By the id of the window.
    pub rects: IndexMap<String, PixelRect>,
    pub seams: Vec<TileSeam>,
}

/// The least a node can be along an axis.
fn minimum_extent(node: &TileTree, axis: SplitDirection, min_pane: ContainerSize) -> f64 {
    match &**node {
        TileNode::Leaf(_) if axis == SplitDirection::Horizontal => min_pane.width,
        TileNode::Leaf(_) => min_pane.height,
        TileNode::Split(split) => {
            let minimums = split
                .children
                .iter()
                .map(|child| minimum_extent(child, axis, min_pane));
            if split.direction == axis {
                sum(minimums)
            } else {
                minimums.fold(f64::NEG_INFINITY, max)
            }
        }
    }
}

/// Raises each extent to its minimum and takes what that needs from those with room to spare. Minimums that do
/// not fit together shrink together.
fn hold_minimums(desired: &[f64], minimums: &[f64], extent: f64) -> Vec<f64> {
    let total_minimum = sum(minimums.iter().copied());
    if total_minimum > extent {
        return minimums
            .iter()
            .map(|value| (value * extent) / total_minimum)
            .collect();
    }
    let minimum = |index: usize| minimums.get(index).copied().unwrap_or(f64::NAN);
    let mut extents = desired.to_vec();
    let mut deficit = 0.0;
    for (index, value) in extents.iter_mut().enumerate() {
        if *value < minimum(index) {
            deficit += minimum(index) - *value;
            *value = minimum(index);
        }
    }
    if deficit <= 0.0 {
        return extents;
    }
    let spare: Vec<f64> = extents
        .iter()
        .enumerate()
        .map(|(index, value)| max(0.0, value - minimum(index)))
        .collect();
    let total_spare = sum(spare.iter().copied());
    extents
        .iter()
        .zip(&spare)
        .map(|(value, spare)| {
            value
                - if total_spare > 0.0 {
                    (deficit * spare) / total_spare
                } else {
                    0.0
                }
        })
        .collect()
}

/// How far each child of a split goes along it: by its share alone, and with the minimums held.
struct Extents {
    desired: Vec<f64>,
    held: Vec<f64>,
}

impl Extents {
    fn of(split: &TileSplit, extent: f64, min_pane: Option<ContainerSize>) -> Self {
        let total = or_one(sum(split.sizes.iter().copied()));
        let desired: Vec<f64> = split
            .sizes
            .iter()
            .map(|size| (extent * size) / total)
            .collect();
        let held = min_pane.map_or_else(
            || desired.clone(),
            |min_pane| {
                let minimums: Vec<f64> = split
                    .children
                    .iter()
                    .map(|child| minimum_extent(child, split.direction, min_pane))
                    .collect();
                hold_minimums(&desired, &minimums, extent)
            },
        );
        Self { desired, held }
    }
}

/// How a tree is laid out.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LayoutOptions {
    /// Between two panes.
    pub gap_px: f64,
    /// How wide a seam is to the pointer.
    pub seam_px: f64,
    pub left: f64,
    pub top: f64,
    /// No pane is made smaller than this.
    pub min_pane: Option<ContainerSize>,
}

#[must_use]
pub fn resolve_tile_layout(
    tree: &TileTree,
    container: ContainerSize,
    options: LayoutOptions,
) -> TileLayout {
    let mut layout = TileLayout::default();
    let whole = PixelRect {
        left: options.left,
        top: options.top,
        width: container.width,
        height: container.height,
    };
    place(tree, whole, &options, &mut layout);
    layout
}

/// The part of `rect` from `start` on along a direction, all the way across.
fn part_of(rect: PixelRect, direction: SplitDirection, start: f64, extent: f64) -> PixelRect {
    match direction {
        SplitDirection::Horizontal => PixelRect {
            left: start,
            width: extent,
            ..rect
        },
        SplitDirection::Vertical => PixelRect {
            top: start,
            height: extent,
            ..rect
        },
    }
}

fn place(node: &TileTree, rect: PixelRect, options: &LayoutOptions, layout: &mut TileLayout) {
    let split = match &**node {
        TileNode::Leaf(leaf) => {
            layout.rects.insert(leaf.window_id.clone(), rect);
            return;
        }
        TileNode::Split(split) => split,
    };
    let (start, extent) = match split.direction {
        SplitDirection::Horizontal => (rect.left, rect.width),
        SplitDirection::Vertical => (rect.top, rect.height),
    };
    let extents = Extents::of(split, extent, options.min_pane).held;
    let mut boundaries = vec![start];
    let mut boundary = start;
    for index in 0..split.children.len() {
        // A saved split can have fewer sizes than children. The rest have no place then, as in the original.
        boundary += extents.get(index).copied().unwrap_or(f64::NAN);
        boundaries.push(boundary);
    }
    let last = split.children.len().saturating_sub(1);
    let gap_half = options.gap_px / 2.0;
    for (index, child) in split.children.iter().enumerate() {
        let from = boundaries[index] + if index > 0 { gap_half } else { 0.0 };
        let to = boundaries[index + 1] - if index < last { gap_half } else { 0.0 };
        let child_rect = part_of(rect, split.direction, from, max(0.0, to - from));
        place(child, child_rect, options, layout);
    }
    for (index, ends) in boundaries.windows(3).enumerate() {
        let seam_start = ends[1] - options.seam_px / 2.0;
        layout.seams.push(TileSeam {
            split_id: split.id.clone(),
            index,
            direction: split.direction,
            rect: part_of(rect, split.direction, seam_start, options.seam_px),
            bounds: part_of(rect, split.direction, ends[0], ends[2] - ends[0]),
        });
    }
}

/// The shares a split has on the screen where the minimums changed them.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeldSplitSizes {
    pub split_id: String,
    pub sizes: Vec<f64>,
}

#[must_use]
pub fn held_split_sizes(
    tree: &TileTree,
    container: ContainerSize,
    gap_px: f64,
    min_pane: ContainerSize,
) -> Vec<HeldSplitSizes> {
    let mut held = Vec::new();
    hold(tree, container, gap_px / 2.0, min_pane, &mut held);
    held
}

fn hold(
    node: &TileTree,
    size: ContainerSize,
    gap_half: f64,
    min_pane: ContainerSize,
    held: &mut Vec<HeldSplitSizes>,
) {
    let TileNode::Split(split) = &**node else {
        return;
    };
    let is_horizontal = split.direction == SplitDirection::Horizontal;
    let extent = if is_horizontal {
        size.width
    } else {
        size.height
    };
    if extent <= 0.0 {
        return;
    }
    let extents = Extents::of(split, extent, Some(min_pane));
    let is_held = |(value, desired): (&f64, &f64)| (value - desired).abs() > 0.5;
    if extents.held.iter().zip(&extents.desired).any(is_held) {
        held.push(HeldSplitSizes {
            split_id: split.id.clone(),
            sizes: extents.held.iter().map(|value| value / extent).collect(),
        });
    }
    let last = split.children.len().saturating_sub(1);
    for (index, child) in split.children.iter().enumerate() {
        let before = if index > 0 { gap_half } else { 0.0 };
        let after = if index < last { gap_half } else { 0.0 };
        let child_extent = max(
            0.0,
            extents.held.get(index).copied().unwrap_or(f64::NAN) - (before + after),
        );
        let child_size = if is_horizontal {
            ContainerSize {
                width: child_extent,
                ..size
            }
        } else {
            ContainerSize {
                height: child_extent,
                ..size
            }
        };
        hold(child, child_size, gap_half, min_pane, held);
    }
}
