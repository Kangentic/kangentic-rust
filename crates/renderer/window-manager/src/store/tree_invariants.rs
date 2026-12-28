//! What has to hold between the windows and the tile tree. A development build looks after every change.

use indexmap::IndexSet;

use super::types::{TileTree, WindowMap, WindowState};
use crate::tiling::tree_ops::collect_window_ids;

/// Every rule the two break, in words.
#[must_use]
pub fn find_window_tree_violations(
    windows: &WindowMap,
    tile_tree: Option<&TileTree>,
) -> Vec<String> {
    let mut violations = Vec::new();
    let leaves = collect_window_ids(tile_tree);
    if tile_tree.is_some() && leaves.len() < 2 {
        violations.push(format!(
            "tile tree has {} leaf (needs >= 2); collapse should have cleared it",
            leaves.len()
        ));
    }
    let mut seen = IndexSet::new();
    let mut duplicates = IndexSet::new();
    for window_id in &leaves {
        if !seen.insert(window_id.as_str()) {
            duplicates.insert(window_id.as_str());
        }
    }
    for window_id in duplicates {
        violations.push(format!(
            "window {window_id} is referenced by multiple tile leaves (duplicate leaf)"
        ));
    }
    for window_id in &seen {
        if !windows.contains_key(*window_id) {
            violations.push(format!("tile leaf references missing window {window_id}"));
        }
    }
    for window in windows.values() {
        let id = &window.id;
        let state = window.state.as_str();
        let in_tree = seen.contains(id.as_str());
        // `!leafId`, which an empty one is too.
        let has_leaf = window.leaf_id.as_ref().is_some_and(|leaf| !leaf.is_empty());
        if in_tree && window.is_dormant() {
            violations.push(format!(
                "window {id} is dormant (parked or retained) but is referenced by a tile leaf (ghost pane)"
            ));
        }
        match window.state {
            WindowState::Tiled => {
                if !in_tree {
                    violations.push(format!(
                        "window {id} is 'tiled' but is not in the tile tree"
                    ));
                }
                if !has_leaf {
                    violations.push(format!("window {id} is 'tiled' but has no leafId"));
                }
            }
            WindowState::Maximized => {
                if in_tree && !has_leaf {
                    violations.push(format!(
                        "window {id} is a tiled-maximized pane but has no leafId"
                    ));
                }
                if !in_tree && has_leaf {
                    violations.push(format!(
                        "window {id} is 'maximized' outside the tree but still has a leafId (dangling)"
                    ));
                }
            }
            WindowState::Floating | WindowState::Snapped => {
                if in_tree {
                    violations.push(format!(
                        "window {id} is '{state}' but is still referenced by a tile leaf (stale leaf)"
                    ));
                }
                if has_leaf {
                    violations.push(format!(
                        "window {id} is '{state}' but still has a leafId (dangling)"
                    ));
                }
            }
        }
    }
    violations
}
