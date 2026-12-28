use kangentic_ui_window_manager::store::geometry::{
    ContainerSize, PixelRect, clamp, clamp_geometry, default_window_geometry, fractional_to_pixels,
    pixels_to_fractional,
};
use kangentic_ui_window_manager::store::monitor_anchor::{
    monitor_anchor_to_task_id, monitor_detail_anchor, parse_monitor_anchor,
};
use kangentic_ui_window_manager::store::tree_invariants::find_window_tree_violations;
use kangentic_ui_window_manager::store::types::{FractionalRect, TileNode, TileTree, WindowMap};
use kangentic_ui_window_manager::tiling::host_arrangement::{
    host_arrangement_tree, is_host_arranged, window_ids_in_reading_order,
};
use kangentic_ui_window_manager::tiling::resolve_layout::{
    HeldSplitSizes, LayoutOptions, held_split_sizes, resolve_tile_layout,
};
use kangentic_ui_window_manager::tiling::tree_ops::{
    TileInsertSide, clamp_tile_ratio, collect_window_ids, equal_sizes, insert_window_into_tree,
    remove_window_from_tree, seam_pair_ratio, set_seam_ratio, set_split_sizes,
    swap_windows_in_tree, tree_contains_window, wrap_tree_with_root,
};
use proptest::prelude::*;
use serde::Deserialize;
use serde_json::{Value, json};

use super::cases;

#[test]
fn geometry() {
    for case in cases("fractional-to-pixels") {
        case.assert_returns(&fractional_to_pixels(case.argument(0), case.argument(1)));
    }
    for case in cases("pixels-to-fractional") {
        case.assert_returns(&pixels_to_fractional(
            case.argument::<PixelRect>(0),
            case.argument(1),
        ));
    }
    for case in cases("clamp") {
        case.assert_returns(&clamp(case.argument(0), case.argument(1), case.argument(2)));
    }
    for case in cases("clamp-geometry") {
        case.assert_returns(&clamp_geometry(case.argument(0)));
    }
    for case in cases("default-window-geometry") {
        case.assert_returns(&default_window_geometry(case.argument(0)));
    }
}

#[test]
fn monitor_anchor() {
    for case in cases("monitor-anchor") {
        let anchor: String = case.argument(0);
        case.assert_returns(&json!({
            "parsed": parse_monitor_anchor(&anchor),
            "taskId": monitor_anchor_to_task_id(&anchor),
        }));
    }
    for case in cases("monitor-detail-anchor") {
        let (project_id, task_id) = (case.argument::<String>(0), case.argument::<String>(1));
        case.assert_returns(&monitor_detail_anchor(&project_id, &task_id));
    }
}

#[test]
fn reading_a_tree() {
    for case in cases("read-tree") {
        let tree: Option<TileTree> = case.argument(0);
        let contains = ["a", "c", "e", "x"].map(|id| {
            tree.as_ref()
                .is_some_and(|tree| tree_contains_window(tree, id))
        });
        case.assert_returns(&json!({
            "ids": collect_window_ids(tree.as_ref()),
            "contains": contains,
            "readingOrder": window_ids_in_reading_order(tree.as_ref()),
        }));
    }
}

fn same(tree: &TileTree, next: Option<&TileTree>) -> Value {
    json!({ "tree": next, "isSame": next == Some(tree) })
}

#[test]
fn changing_a_tree() {
    for case in cases("clamp-tile-ratio") {
        case.assert_returns(&clamp_tile_ratio(case.argument(0)));
    }
    for case in cases("equal-sizes") {
        case.assert_returns(&equal_sizes(case.argument(0)));
    }
    for case in cases("swap-windows-in-tree") {
        let (tree, first, second): (TileTree, String, String) =
            (case.argument(0), case.argument(1), case.argument(2));
        case.assert_returns(&same(
            &tree,
            Some(&swap_windows_in_tree(&tree, &first, &second)),
        ));
    }
    for case in cases("remove-window-from-tree") {
        let (tree, id): (TileTree, String) = (case.argument(0), case.argument(1));
        case.assert_returns(&same(
            &tree,
            remove_window_from_tree(Some(&tree), &id).as_ref(),
        ));
    }
    for case in cases("insert-window-into-tree") {
        let (tree, target, side): (TileTree, String, TileInsertSide) =
            (case.argument(0), case.argument(1), case.argument(2));
        let (leaf_id, split_id) = ("new-leaf".to_owned(), "new-split".to_owned());
        let next = insert_window_into_tree(&tree, &target, "new", leaf_id, split_id, side);
        case.assert_returns(&same(&tree, Some(&next)));
    }
    for case in cases("wrap-tree-with-root") {
        let new = TileNode::leaf("leaf-new".to_owned(), "new");
        case.assert_returns(&wrap_tree_with_root(
            &case.argument(0),
            new,
            case.argument(1),
            "new-split".to_owned(),
        ));
    }
    for case in cases("set-seam-ratio") {
        let (tree, id, index): (TileTree, String, usize) =
            (case.argument(0), case.argument(1), case.argument(2));
        let next = set_seam_ratio(&tree, &id, index, case.argument(3));
        let mut result = same(&tree, Some(&next));
        result["ratio"] = json!(seam_pair_ratio(&next, &id, index));
        case.assert_returns(&result);
    }
    for case in cases("set-split-sizes") {
        let (tree, id, sizes): (TileTree, String, Vec<f64>) =
            (case.argument(0), case.argument(1), case.argument(2));
        case.assert_returns(&same(&tree, Some(&set_split_sizes(&tree, &id, &sizes))));
    }
}

#[derive(Default, Deserialize)]
struct Origin {
    left: f64,
    top: f64,
}

#[test]
fn laying_a_tree_out() {
    for case in cases("resolve-tile-layout") {
        let origin = case.argument::<Option<Origin>>(4).unwrap_or_default();
        let options = LayoutOptions {
            gap_px: case.argument(2),
            seam_px: case.argument(3),
            left: origin.left,
            top: origin.top,
            min_pane: case.argument(5),
        };
        case.assert_returns(&resolve_tile_layout(
            &case.argument(0),
            case.argument(1),
            options,
        ));
    }
    for case in cases("held-split-sizes") {
        case.assert_returns(&held_split_sizes(
            &case.argument(0),
            case.argument(1),
            case.argument(2),
            case.argument(3),
        ));
    }
}

#[test]
fn the_grid_of_a_layer() {
    for case in cases("host-arrangement-tree") {
        let mut made = 0;
        let tree = host_arrangement_tree(&case.argument::<Vec<String>>(0), &mut |kind| {
            made += 1;
            format!("{}-{made}", kind.as_str())
        });
        case.assert_returns(&tree);
    }
    for case in cases("is-host-arranged") {
        let tree: Option<TileTree> = case.argument(1);
        case.assert_returns(&is_host_arranged(
            &case.argument(0),
            tree.as_ref(),
            case.argument(2),
        ));
    }
}

#[test]
fn what_a_tree_breaks() {
    for case in cases("find-window-tree-violations") {
        let tree: Option<TileTree> = case.argument(1);
        case.assert_returns(&find_window_tree_violations(
            &case.argument::<WindowMap>(0),
            tree.as_ref(),
        ));
    }
}

proptest! {
    /// A layout that adopts the sizes the minimums gave it shows the same panes, and needs none held again.
    #[test]
    fn held_sizes_stay_held(
        shares in prop::collection::vec(0.01_f64..1.0, 2..5),
        width in 200.0_f64..2000.0,
    ) {
        let children = (0..shares.len()).map(|index| TileNode::leaf(format!("leaf-{index}"), index.to_string()));
        let direction = kangentic_ui_window_manager::store::types::SplitDirection::Horizontal;
        let tree = TileNode::split("row".to_owned(), direction, children.collect(), shares);
        let container = ContainerSize { width, height: 500.0 };
        let min_pane = ContainerSize { width: 150.0, height: 100.0 };
        let held = held_split_sizes(&tree, container, 0.0, min_pane);
        if let [HeldSplitSizes { split_id, sizes }] = held.as_slice() {
            let adopted = set_split_sizes(&tree, split_id, sizes);
            let options = LayoutOptions { min_pane: Some(min_pane), ..LayoutOptions::default() };
            let panes = |tree: &TileTree| resolve_tile_layout(tree, container, options).rects;
            for (before, after) in panes(&tree).values().zip(panes(&adopted).values()) {
                let sides = [
                    (before.left, after.left), (before.top, after.top),
                    (before.width, after.width), (before.height, after.height),
                ];
                prop_assert!(sides.iter().all(|(before, after)| (before - after).abs() < 1e-6));
            }
            prop_assert!(held_split_sizes(&adopted, container, 0.0, min_pane).is_empty());
        }
    }

    #[test]
    fn a_place_in_pixels_and_back(x in 0.0_f64..1.0, y in 0.0_f64..1.0, w in 0.0_f64..1.0, h in 0.0_f64..1.0) {
        let container = ContainerSize { width: 1280.0, height: 720.0 };
        let back = pixels_to_fractional(
            fractional_to_pixels(FractionalRect::new(x, y, w, h), container),
            container,
        );
        for (before, after) in [(x, back.x), (y, back.y), (w, back.w), (h, back.h)] {
            prop_assert!((before - after).abs() < 1e-9);
        }
    }
}
