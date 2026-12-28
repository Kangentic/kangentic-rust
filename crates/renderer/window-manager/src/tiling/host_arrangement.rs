//! The grid a layer arranges its windows in by itself, for up to four of them.

use super::resolve_layout::{LayoutOptions, resolve_tile_layout};
use super::tree_ops::equal_sizes;
use crate::store::geometry::ContainerSize;
use crate::store::types::{
    FractionalRect, SplitDirection, TileNode, TileTree, WindowMap, WindowState,
};

/// What an id in the tile tree is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileIdKind {
    Split,
    Leaf,
}

impl TileIdKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Split => "split",
            Self::Leaf => "leaf",
        }
    }
}

/// Gives each new id of a tree.
pub type NextTileId<'a> = &'a mut dyn FnMut(TileIdKind) -> String;

fn leaf(window_id: &str, next_id: NextTileId<'_>) -> TileTree {
    TileNode::leaf(next_id(TileIdKind::Leaf), window_id)
}

fn split(direction: SplitDirection, children: [TileTree; 2], next_id: NextTileId<'_>) -> TileTree {
    TileNode::split(
        next_id(TileIdKind::Split),
        direction,
        children.into(),
        equal_sizes(2),
    )
}

/// Two side by side, a third under the second, and a fourth under it with the third under the first. A fifth
/// has no place, and one window needs no tree.
#[must_use]
pub fn host_arrangement_tree<Id: AsRef<str>>(
    window_ids: &[Id],
    next_id: NextTileId<'_>,
) -> Option<TileTree> {
    use SplitDirection::{Horizontal, Vertical};
    let id = |index: usize| window_ids.get(index).map(AsRef::as_ref);
    let (first, second) = (id(0)?, id(1)?);
    let columns = match (id(2), id(3)) {
        (None, _) => [leaf(first, next_id), leaf(second, next_id)],
        (Some(third), None) => {
            let left = leaf(first, next_id);
            let right = [leaf(second, next_id), leaf(third, next_id)];
            [left, split(Vertical, right, next_id)]
        }
        (Some(third), Some(fourth)) => {
            let left = [leaf(first, next_id), leaf(third, next_id)];
            let left = split(Vertical, left, next_id);
            let right = [leaf(second, next_id), leaf(fourth, next_id)];
            [left, split(Vertical, right, next_id)]
        }
    };
    Some(split(Horizontal, columns, next_id))
}

/// The tree without its ids and sizes: `h(l,v(l,l))`.
fn shape_of(node: &TileTree) -> String {
    match &**node {
        TileNode::Leaf(_) => "l".to_owned(),
        TileNode::Split(split) => {
            let direction = match split.direction {
                SplitDirection::Horizontal => 'h',
                SplitDirection::Vertical => 'v',
            };
            let children: Vec<String> = split.children.iter().map(shape_of).collect();
            format!("{direction}({})", children.join(","))
        }
    }
}

const TOLERANCE: f64 = 1e-6;

fn fills_overlay(rect: FractionalRect) -> bool {
    rect.x.abs() < TOLERANCE
        && rect.y.abs() < TOLERANCE
        && (rect.w - 1.0).abs() < TOLERANCE
        && (rect.h - 1.0).abs() < TOLERANCE
}

/// Whether the windows are where [`host_arrangement_tree`] puts them. The seams can be anywhere.
#[must_use]
pub fn is_host_arranged(
    windows: &WindowMap,
    tile_tree: Option<&TileTree>,
    tile_tree_rect: FractionalRect,
) -> bool {
    let live: Vec<_> = windows
        .values()
        .filter(|window| !window.is_dormant())
        .collect();
    match (live.as_slice(), tile_tree) {
        ([], tree) => tree.is_none(),
        ([only], tree) => {
            tree.is_none() && only.state == WindowState::Floating && fills_overlay(only.geometry)
        }
        (_, None) => false,
        (live, Some(tree)) => {
            let ids: Vec<&str> = live.iter().map(|window| window.id.as_str()).collect();
            fills_overlay(tile_tree_rect)
                && live.iter().all(|window| window.state == WindowState::Tiled)
                && host_arrangement_tree(&ids, &mut |_| String::new())
                    .is_some_and(|preset| shape_of(&preset) == shape_of(tree))
        }
    }
}

fn window_at(node: &TileTree, path: &[usize]) -> Option<String> {
    let mut current = node;
    for index in path {
        let TileNode::Split(split) = &**current else {
            return None;
        };
        current = split.children.get(*index)?;
    }
    match &**current {
        TileNode::Leaf(leaf) => Some(leaf.window_id.clone()),
        TileNode::Split(_) => None,
    }
}

/// The panes of a grid as they are read, whatever its seams are at.
fn preset_reading_paths(shape: &str) -> Option<&'static [&'static [usize]]> {
    match shape {
        "h(l,l)" => Some(&[&[0], &[1]]),
        "h(l,v(l,l))" => Some(&[&[0], &[1, 0], &[1, 1]]),
        "h(v(l,l),v(l,l))" => Some(&[&[0, 0], &[1, 0], &[0, 1], &[1, 1]]),
        _ => None,
    }
}

/// From top to bottom, and from left to right in a row.
#[must_use]
pub fn window_ids_in_reading_order(tree: Option<&TileTree>) -> Vec<String> {
    let Some(tree) = tree else {
        return Vec::new();
    };
    if let Some(paths) = preset_reading_paths(&shape_of(tree)) {
        return paths
            .iter()
            .filter_map(|path| window_at(tree, path))
            .collect();
    }
    let unit = ContainerSize {
        width: 1.0,
        height: 1.0,
    };
    let layout = resolve_tile_layout(tree, unit, LayoutOptions::default());
    // `Math.round`. The zero makes one of a negative zero.
    let round = |value: f64| (value * 1000.0 + 0.5).floor() + 0.0;
    let mut placed: Vec<_> = layout.rects.into_iter().collect();
    placed.sort_by(|(_, first), (_, second)| {
        round(first.top)
            .total_cmp(&round(second.top))
            .then(round(first.left).total_cmp(&round(second.left)))
    });
    placed.into_iter().map(|(window_id, _)| window_id).collect()
}
