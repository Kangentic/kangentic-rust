//! Changes to the tile tree. Each gives back a new tree, or the same one when nothing changed.

use kangentic_ui_stores_board::Shared;
use serde::{Deserialize, Serialize};

use crate::store::geometry::{max, min, or_one};
use crate::store::types::{SplitDirection, TileLeaf, TileNode, TileSplit, TileTree};

/// The side of a pane a window is put on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TileInsertSide {
    Left,
    Right,
    Top,
    Bottom,
}

impl TileInsertSide {
    #[must_use]
    pub fn direction(self) -> SplitDirection {
        match self {
            Self::Left | Self::Right => SplitDirection::Horizontal,
            Self::Top | Self::Bottom => SplitDirection::Vertical,
        }
    }

    /// Whether what is put there comes before what was there.
    #[must_use]
    pub fn is_first(self) -> bool {
        matches!(self, Self::Left | Self::Top)
    }
}

pub const MIN_TILE_RATIO: f64 = 0.1;
pub const MAX_TILE_RATIO: f64 = 0.9;

#[must_use]
pub fn clamp_tile_ratio(ratio: f64) -> f64 {
    min(MAX_TILE_RATIO, max(MIN_TILE_RATIO, ratio))
}

#[must_use]
#[expect(clippy::cast_precision_loss, reason = "a tree has a handful of panes")]
pub fn equal_sizes(count: usize) -> Vec<f64> {
    vec![1.0 / count as f64; count]
}

/// The sum as `reduce` makes it, from the first to the last and from a plain zero.
pub(crate) fn sum(values: impl IntoIterator<Item = f64>) -> f64 {
    values.into_iter().fold(0.0, |total, value| total + value)
}

fn normalize_sizes(sizes: &[f64]) -> Vec<f64> {
    let total = or_one(sum(sizes.iter().copied()));
    sizes.iter().map(|size| size / total).collect()
}

/// `first` before `second`, or after it.
fn in_order<T>(is_first: bool, first: T, second: T) -> Vec<T> {
    if is_first {
        vec![first, second]
    } else {
        vec![second, first]
    }
}

#[must_use]
pub fn tree_contains_window(tree: &TileTree, window_id: &str) -> bool {
    match &**tree {
        TileNode::Leaf(leaf) => leaf.window_id == window_id,
        TileNode::Split(split) => split
            .children
            .iter()
            .any(|child| tree_contains_window(child, window_id)),
    }
}

/// The windows of the tree, from its first pane to its last.
#[must_use]
pub fn collect_window_ids(tree: Option<&TileTree>) -> Vec<String> {
    fn collect(tree: &TileTree, ids: &mut Vec<String>) {
        match &**tree {
            TileNode::Leaf(leaf) => ids.push(leaf.window_id.clone()),
            TileNode::Split(split) => split.children.iter().for_each(|child| collect(child, ids)),
        }
    }
    let mut ids = Vec::new();
    if let Some(tree) = tree {
        collect(tree, &mut ids);
    }
    ids
}

/// The split with `change` made to each child, or the same node when every child stays the same.
fn with_children(
    node: &TileTree,
    split: &TileSplit,
    mut change: impl FnMut(&TileTree) -> TileTree,
) -> TileTree {
    let children: Vec<TileTree> = split.children.iter().map(&mut change).collect();
    if children == split.children {
        return node.clone();
    }
    Shared::new(TileNode::Split(TileSplit {
        children,
        ..split.clone()
    }))
}

/// The split with these children and sizes.
fn resized(split: &TileSplit, children: Vec<TileTree>, sizes: Vec<f64>) -> TileTree {
    TileNode::split(split.id.clone(), split.direction, children, sizes)
}

#[must_use]
pub fn swap_windows_in_tree(
    tree: &TileTree,
    first_window_id: &str,
    second_window_id: &str,
) -> TileTree {
    fn swap(node: &TileTree, first: &str, second: &str) -> TileTree {
        match &**node {
            TileNode::Split(split) => {
                with_children(node, split, |child| swap(child, first, second))
            }
            TileNode::Leaf(TileLeaf { id, window_id }) if window_id == first => {
                TileNode::leaf(id.clone(), second)
            }
            TileNode::Leaf(TileLeaf { id, window_id }) if window_id == second => {
                TileNode::leaf(id.clone(), first)
            }
            TileNode::Leaf(_) => node.clone(),
        }
    }
    if first_window_id == second_window_id
        || !tree_contains_window(tree, first_window_id)
        || !tree_contains_window(tree, second_window_id)
    {
        return tree.clone();
    }
    swap(tree, first_window_id, second_window_id)
}

/// Takes a window out. A split left with one child becomes that child, and an empty tree is none.
#[must_use]
pub fn remove_window_from_tree(tree: Option<&TileTree>, window_id: &str) -> Option<TileTree> {
    let tree = tree?;
    let split = match &**tree {
        TileNode::Leaf(leaf) => return (leaf.window_id != window_id).then(|| tree.clone()),
        TileNode::Split(split) => split,
    };
    let mut children = Vec::with_capacity(split.children.len());
    let mut sizes = Vec::with_capacity(split.children.len());
    for (index, child) in split.children.iter().enumerate() {
        if let Some(left) = remove_window_from_tree(Some(child), window_id) {
            children.push(left);
            sizes.push(split.sizes.get(index).copied().unwrap_or(f64::NAN));
        }
    }
    if children == split.children {
        return Some(tree.clone());
    }
    if children.len() < 2 {
        return children.pop();
    }
    Some(resized(split, children, normalize_sizes(&sizes)))
}

/// Puts a window beside another one. Along the direction the two are already split in it joins that split, and
/// all its panes become equal. Across it, the pane is split in two.
#[must_use]
pub fn insert_window_into_tree(
    tree: &TileTree,
    target_window_id: &str,
    new_window_id: &str,
    new_leaf_id: String,
    new_split_id: String,
    side: TileInsertSide,
) -> TileTree {
    let insertion = Insertion {
        target_window_id,
        leaf: TileNode::leaf(new_leaf_id, new_window_id),
        split_id: new_split_id,
        side,
    };
    insertion.replace_leaf_in(tree)
}

struct Insertion<'a> {
    target_window_id: &'a str,
    leaf: TileTree,
    split_id: String,
    side: TileInsertSide,
}

impl Insertion<'_> {
    fn beside(&self, target: &TileTree) -> TileTree {
        TileNode::split(
            self.split_id.clone(),
            self.side.direction(),
            in_order(self.side.is_first(), self.leaf.clone(), target.clone()),
            vec![0.5, 0.5],
        )
    }

    fn is_target(&self, node: &TileTree) -> bool {
        matches!(&**node, TileNode::Leaf(leaf) if leaf.window_id == self.target_window_id)
    }

    fn replace_leaf_in(&self, node: &TileTree) -> TileTree {
        let TileNode::Split(split) = &**node else {
            return if self.is_target(node) {
                self.beside(node)
            } else {
                node.clone()
            };
        };
        let Some(target) = split
            .children
            .iter()
            .position(|child| self.is_target(child))
        else {
            return with_children(node, split, |child| self.replace_leaf_in(child));
        };
        let mut children = split.children.clone();
        if split.direction == self.side.direction() {
            let place = if self.side.is_first() {
                target
            } else {
                target + 1
            };
            children.insert(place, self.leaf.clone());
            let sizes = equal_sizes(children.len());
            return resized(split, children, sizes);
        }
        children[target] = self.beside(&split.children[target]);
        resized(split, children, split.sizes.clone())
    }
}

/// Puts a tree along an edge of another one.
#[must_use]
pub fn wrap_tree_with_root(
    existing: &TileTree,
    new_subtree: TileTree,
    side: TileInsertSide,
    new_split_id: String,
) -> TileTree {
    if let TileNode::Split(split) = &**existing
        && split.direction == side.direction()
    {
        let mut children = split.children.clone();
        let place = if side.is_first() { 0 } else { children.len() };
        children.insert(place, new_subtree);
        let sizes = equal_sizes(children.len());
        return resized(split, children, sizes);
    }
    TileNode::split(
        new_split_id,
        side.direction(),
        in_order(side.is_first(), new_subtree, existing.clone()),
        vec![0.5, 0.5],
    )
}

/// Divides what two neighbors have together: `pair_ratio` of it goes to the one before the seam.
#[must_use]
pub fn set_seam_ratio(tree: &TileTree, split_id: &str, index: usize, pair_ratio: f64) -> TileTree {
    let TileNode::Split(split) = &**tree else {
        return tree.clone();
    };
    if split.id != split_id {
        return with_children(tree, split, |child| {
            set_seam_ratio(child, split_id, index, pair_ratio)
        });
    }
    if index + 1 >= split.sizes.len() {
        return tree.clone();
    }
    let pair = split.sizes[index] + split.sizes[index + 1];
    let ratio = clamp_tile_ratio(pair_ratio);
    let mut sizes = split.sizes.clone();
    sizes[index] = pair * ratio;
    sizes[index + 1] = pair * (1.0 - ratio);
    resized(split, split.children.clone(), sizes)
}

/// Sets the share of every child of a split. Shares it cannot take leave the tree the same.
#[must_use]
pub fn set_split_sizes(tree: &TileTree, split_id: &str, sizes: &[f64]) -> TileTree {
    let TileNode::Split(split) = &**tree else {
        return tree.clone();
    };
    if split.id != split_id {
        return with_children(tree, split, |child| set_split_sizes(child, split_id, sizes));
    }
    // A NaN is not above zero either.
    if sizes.len() != split.children.len() || !sizes.iter().all(|size| *size > 0.0) {
        return tree.clone();
    }
    let total = sum(sizes.iter().copied());
    let sizes = sizes.iter().map(|size| size / total).collect();
    resized(split, split.children.clone(), sizes)
}

/// The share of the first of two neighbors in what they have together.
#[must_use]
pub fn seam_pair_ratio(tree: &TileTree, split_id: &str, index: usize) -> Option<f64> {
    let TileNode::Split(split) = &**tree else {
        return None;
    };
    if split.id != split_id {
        return split
            .children
            .iter()
            .find_map(|child| seam_pair_ratio(child, split_id, index));
    }
    if index + 1 >= split.sizes.len() {
        return None;
    }
    let pair = split.sizes[index] + split.sizes[index + 1];
    (pair > 0.0).then(|| split.sizes[index] / pair)
}
