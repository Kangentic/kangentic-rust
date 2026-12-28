use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashSet};
use std::rc::Rc;

use kangentic_ui_stores_board::Shared;
use kangentic_ui_window_manager::bridge::retained_task_snapshots::plan_window_retention;
use kangentic_ui_window_manager::dnd::drop_zone::{
    CandidatePane, DragPoint, collect_candidate_panes, resolve_dock_target,
};
use kangentic_ui_window_manager::dnd::snap::{detect_screen_dock_edge, snap_edge_to_geometry};
use kangentic_ui_window_manager::dnd::snap_zones::{SnapAction, classify_snap_zone, next_snap};
use kangentic_ui_window_manager::light_dismiss::resolve_light_dismiss_targets;
use kangentic_ui_window_manager::{ManagedWindow, TileTree, WindowManagers};
use serde::Deserialize;
use serde_json::json;

use crate::{cases, samples};

#[test]
fn an_edge_of_the_layer() {
    for case in cases("detect-screen-dock-edge") {
        case.assert_returns(&detect_screen_dock_edge(
            case.argument(0),
            case.argument(1),
            case.argument(2),
        ));
    }
    for case in cases("snap-edge-to-geometry") {
        case.assert_returns(&snap_edge_to_geometry(case.argument(0)));
    }
}

#[test]
fn snapping_with_the_keys() {
    for case in cases("classify-snap-zone") {
        case.assert_returns(&classify_snap_zone(case.argument(0)));
    }
    for case in cases("next-snap") {
        case.assert_returns(&match next_snap(case.argument(0), case.argument(1)) {
            SnapAction::None => json!({ "kind": "none" }),
            SnapAction::Maximize => json!({ "kind": "maximize" }),
            SnapAction::Restore => json!({ "kind": "restore" }),
            SnapAction::Dock(edge) => json!({ "kind": "dock", "edge": edge }),
            SnapAction::Snap(zone) => {
                json!({ "kind": "snap", "zone": zone, "geometry": zone.geometry() })
            }
        });
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DockInput {
    pointer_x: f64,
    pointer_y: f64,
    candidates: Vec<CandidatePane>,
    delta_x: f64,
    delta_y: f64,
}

#[test]
fn a_window_to_drop_on() {
    for case in cases("collect-candidate-panes") {
        let tree: Option<TileTree> = case.argument(2);
        case.assert_returns(&collect_candidate_panes(
            &case.argument::<String>(0),
            &case.argument(1),
            tree.as_ref(),
            case.argument(3),
            case.argument(4),
        ));
    }
    for case in cases("resolve-dock-target") {
        let input: DockInput = case.argument(0);
        let point = DragPoint {
            x: input.pointer_x,
            y: input.pointer_y,
            delta_x: input.delta_x,
            delta_y: input.delta_y,
        };
        case.assert_returns(&resolve_dock_target(point, &input.candidates));
    }
}

#[test]
fn a_click_outside() {
    for case in cases("resolve-light-dismiss-targets") {
        let focused: Option<String> = case.argument(2);
        case.assert_returns(&resolve_light_dismiss_targets(
            case.argument(0),
            &case.argument(1),
            focused.as_deref(),
        ));
    }
}

#[test]
fn a_project_switch() {
    for case in cases("plan-window-retention") {
        let windows: Vec<ManagedWindow> = case.argument(0);
        let mounted: HashSet<String> = case.argument(1);
        let plan = plan_window_retention(&windows, |task_id| mounted.contains(task_id));
        case.assert_returns(&json!({
            "retainAnchors": plan.retain_anchors,
            "snapshotTaskIds": plan.snapshot_task_ids.iter().collect::<BTreeSet<_>>(),
        }));
    }
}

#[test]
fn the_tasks_of_kept_windows() {
    let tasks = WindowManagers::default().retained_tasks;
    let task = |id: &str| Shared::new(samples::task(&json!({ "id": id })));
    tasks.capture([task("a"), task("b")]);
    let newer = task("b");
    tasks.capture([newer.clone()]);
    assert_eq!(tasks.get("b"), Some(newer));
    tasks.prune(&HashSet::from(["b".to_owned()]));
    assert!(tasks.get("a").is_none());
    assert!(tasks.get("b").is_some());
}

#[test]
fn a_layer_comes_and_goes() {
    let layers = WindowManagers::default();
    let heard = Rc::new(Cell::new(0));
    let listening = layers.mounts.subscribe({
        let heard = Rc::clone(&heard);
        move || heard.set(heard.get() + 1)
    });
    assert!(!layers.mounts.is_mounted(&layers.monitor));
    let mounted = layers.mounts.mark_mounted(&layers.monitor);
    assert!(layers.mounts.is_mounted(&layers.monitor));
    assert!(!layers.mounts.is_mounted(&layers.board));
    drop(mounted);
    assert!(!layers.mounts.is_mounted(&layers.monitor));
    assert_eq!(heard.get(), 2);
    drop(listening);
    drop(layers.mounts.mark_mounted(&layers.board));
    assert_eq!(heard.get(), 2);
}

#[test]
fn asking_a_window_to_close() {
    let closers = WindowManagers::default().closers;
    let asked = Rc::new(RefCell::new(Vec::new()));
    for name in ["first", "second"] {
        let (asked, own) = (Rc::clone(&asked), closers.clone());
        closers.register("board-window-1", move || {
            asked.borrow_mut().push(name);
            // A window that closes takes its own entry out.
            own.unregister("board-window-1");
        });
    }
    closers.request_close("board-window-2");
    closers.request_close("board-window-1");
    closers.request_close("board-window-1");
    assert_eq!(*asked.borrow(), ["second"]);
}
