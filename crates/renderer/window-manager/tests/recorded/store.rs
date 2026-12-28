use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use dioxus::prelude::{VNode, VirtualDom};
use kangentic_shared_types::SerializedWorkspace;
use kangentic_ui_window_manager::store::geometry::ContainerSize;
use kangentic_ui_window_manager::store::window_store::WindowManagerOptions;
use kangentic_ui_window_manager::{
    FractionalRect, OpenWindow, WindowContentKind, WindowManager, WindowManagers, window_managers,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::cases;

/// One action of a recording: its name, and what it was called with.
pub struct Step(pub Vec<Value>);

impl Step {
    fn name(&self) -> &str {
        self.0[0].as_str().expect("a step starts with its name")
    }

    fn value<T: DeserializeOwned>(&self, index: usize) -> T {
        let value = self.0.get(index + 1).cloned().unwrap_or_default();
        serde_json::from_value(value).unwrap_or_else(|error| panic!("{:?}: {error}", self.0))
    }

    fn text(&self, index: usize) -> String {
        self.value(index)
    }
}

fn layer(kind: WindowContentKind) -> WindowManager {
    WindowManager::new(WindowManagerOptions {
        id_prefix: "w",
        kind,
        anchor_to_task_id: None,
    })
}

pub fn act(manager: &WindowManager, step: &Step) -> Value {
    match step.name() {
        "openWindow" => return json!(manager.open_window(step.value(0))),
        "serializeWorkspace" => return json!(manager.serialize_workspace()),
        "clearWindowScrollTarget" => manager.clear_window_scroll_target(&step.text(0)),
        "clearConversationTab" => manager.clear_conversation_tab(&step.text(0)),
        "closeWindow" => manager.close_window(&step.text(0)),
        "parkWindow" => manager.park_window(&step.text(0)),
        "unparkWindow" => manager.unpark_window(&step.text(0)),
        "extendGuestGrace" => manager.extend_guest_grace(&step.text(0), step.value(1)),
        "releaseRetainedWindows" => manager.release_retained_windows(&step.text(0)),
        "focusWindow" => manager.focus_window(&step.text(0)),
        "setGeometry" => manager.set_geometry(&step.text(0), step.value(1)),
        "maximizeWindow" => manager.maximize_window(&step.text(0)),
        "snapWindow" => manager.snap_window(&step.text(0), step.value(1)),
        "dockWindow" => manager.dock_window(&step.text(0), step.value(1)),
        "dockIntoWindow" => manager.dock_into_window(&step.text(0), &step.text(1), step.value(2)),
        "setSeamRatio" => manager.set_seam_ratio(&step.text(0), step.value(1), step.value(2)),
        "setSplitSizes" => manager.set_split_sizes(&step.text(0), &step.value::<Vec<f64>>(1)),
        "setTileTreeRect" => manager.set_tile_tree_rect(step.value(0)),
        "enforceMinPaneSize" => {
            let size = |width, height| ContainerSize {
                width: step.value(width),
                height: step.value(height),
            };
            manager.enforce_min_pane_size(size(0, 1), size(2, 3));
        }
        "untileWindow" => manager.untile_window(&step.text(0)),
        "arrangeTiles" => manager.arrange_tiles(&step.value::<Vec<String>>(0)),
        "setExpandedWindow" => {
            manager.set_expanded_window(step.value::<Option<String>>(0).as_deref())
        }
        "swapWindows" => manager.swap_windows(&step.text(0), &step.text(1)),
        "toggleMaximizeWindow" => manager.toggle_maximize_window(&step.text(0)),
        "restoreWindow" => manager.restore_window(&step.text(0)),
        "retainWindows" => manager.retain_windows(&step.text(0), &step.value::<Vec<String>>(1)),
        "restoreOwn" => {
            manager.apply_workspace(&manager.serialize_workspace(), &|_, _| None, &|_, _| true);
        }
        "applyWorkspace" => {
            let workspace: SerializedWorkspace = step.value(0);
            let sessions: HashMap<String, String> = step.value(1);
            let known: Option<Vec<String>> = step.value(2);
            manager.apply_workspace(
                &workspace,
                &|anchor, _| sessions.get(anchor).cloned(),
                &|anchor, kind| {
                    known.as_ref().is_none_or(|known| {
                        known.iter().any(|known| {
                            known == anchor || *known == format!("{}/{anchor}", kind.as_str())
                        })
                    })
                },
            );
        }
        other => panic!("no action {other}"),
    }
    Value::Null
}

fn steps(case: &kangentic_port_fixtures::Case) -> impl Iterator<Item = Step> {
    case.argument::<Vec<Vec<Value>>>(1).into_iter().map(Step)
}

#[test]
fn every_action() {
    for case in cases("window-store") {
        let manager = layer(case.argument(0));
        let left: Vec<Value> = steps(&case)
            .map(|step| {
                let before = manager.get();
                let answer = act(&manager, &step);
                let after = manager.get();
                let mut left = json!({
                    "answer": answer,
                    "isSameWindows": before.windows == after.windows,
                    "isSameTree": before.tile_tree == after.tile_tree,
                    "state": &*after,
                });
                // An action that gives nothing back gives `undefined`, which leaves no key.
                if answer.is_null() {
                    left.as_object_mut()
                        .expect("an object")
                        .shift_remove("answer");
                }
                left
            })
            .collect();
        case.assert_returns(&left);
    }
}

#[test]
fn long_runs_in_any_order() {
    let places = |rect: FractionalRect| [rect.x, rect.y, rect.w, rect.h];
    for case in cases("window-store-wanders") {
        let manager = layer(case.argument(0));
        let left: Vec<Value> = steps(&case)
            .map(|step| {
                act(&manager, &step);
                let state = manager.get();
                let windows: Vec<Value> = state
                    .windows
                    .values()
                    .map(|window| {
                        json!([
                            window.id,
                            window.state,
                            window.z_index,
                            window.leaf_id,
                            places(window.geometry),
                            window.restore_geometry.map(places),
                            window.parked,
                            window.retained_project_id,
                        ])
                    })
                    .collect();
                json!([
                    windows,
                    &*state.order,
                    state.focused_window_id,
                    state.z_counter,
                    state.tile_tree,
                    places(state.tile_tree_rect),
                    state.expanded_window_id,
                ])
            })
            .collect();
        case.assert_returns(&left);
    }
}

#[test]
fn a_layer_is_its_own() {
    let layers = WindowManagers::default();
    let ids: Vec<String> = layers
        .all()
        .into_iter()
        .map(|layer| {
            layer.open_window(OpenWindow {
                anchor: "project:task".to_owned(),
                ..Default::default()
            })
        })
        .collect();
    assert_eq!(
        ids,
        [
            "board-window-1",
            "cmd-window-1",
            "mon-window-1",
            "mem-window-1",
            "wf-window-1"
        ]
    );
    let tasks = layers.all().map(|layer| layer.task_id_of("project:task"));
    assert_eq!(
        tasks,
        [
            "project:task",
            "project:task",
            "task",
            "project:task",
            "task"
        ]
    );
}

#[test]
fn the_page_has_one_set_of_layers() {
    let open = Rc::new(Cell::new(0));
    let mut dom = VirtualDom::new_with_props(
        |open: Rc<Cell<usize>>| {
            window_managers().board.open_window(OpenWindow::default());
            open.set(window_managers().board.get().windows.len());
            VNode::empty()
        },
        Rc::clone(&open),
    );
    dom.rebuild_in_place();
    assert_eq!(open.get(), 1);
}
