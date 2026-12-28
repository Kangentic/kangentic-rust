//! `ui-window-manager`' example pages.
//!
//! The page `walks` is what `scripts/port-walk.ts` plays on. `../original/` has the same of the original's windows.
#![expect(clippy::unwrap_used, reason = "an example page fails by panicking")]
#![allow(
    unused_imports,
    dead_code,
    reason = "the tests use the rest of these files"
)]

#[path = "../../tests/task_window/changes.rs"]
mod changes;
#[path = "../../../components/common/examples/pages/outside.rs"]
mod common;
mod example_app;
#[path = "../../../components/dialogs/task-detail/window/examples/pages/outside.rs"]
mod outside;
#[path = "../../../components/dialogs/task-detail/window/tests/shared/mod.rs"]
mod shared;
#[path = "../../../components/dialogs/task-detail/window/tests/recorded/stage.rs"]
mod stage;
#[path = "../../tests/task_window/views.rs"]
mod views;
mod walks;

use dioxus::prelude::*;
use kangentic_shared_types::SerializedWorkspace;
use kangentic_ui_kit::pages::{Page, Pages};
use kangentic_ui_window_manager::components::{WindowLayer, WindowManagerLayer};
use kangentic_ui_window_manager::persistence::restore_workspace::restore_workspace_for_project;
use kangentic_ui_window_manager::store::geometry::ContainerSize;
use kangentic_ui_window_manager::{OpenWindow, WindowManagerLayerOptions, WindowsApp};
use serde_json::{Value, json};

use example_app::{PROJECT, use_example_app};

fn main() {
    kangentic_ui_kit::make_room_for_patches();
    dioxus::launch(app);
}

fn app() -> Element {
    let page = |name, show| Page { name, show };
    let pages = vec![
        page("floating", Floating),
        page("tiled", Tiled),
        page("conversation", Conversation),
        page("arranged-by-host", ArrangedByHost),
        page("walks", walks::Walks),
    ];
    rsx! {
        Pages { pages }
    }
}

/// A window as it is saved, at the place that the web demo's scenes open one.
fn saved(anchor: &str, kind: &str, state: &str, x: f64, y: f64, w: f64) -> Value {
    json!({
        "taskId": anchor, "kind": kind, "title": anchor, "state": state,
        "geometry": { "x": x, "y": y, "w": w, "h": 0.7 },
        "restoreGeometry": { "x": 0.18, "y": 0.15, "w": 0.64, "h": 0.7 },
    })
}

/// Restores a saved layout, unless a live update kept the windows.
fn restore(app: &WindowsApp, windows: &[Value], tiles: &Value, focused: &str) {
    if !app.layers.board.get().windows.is_empty() {
        return;
    }
    let workspace = json!({
        "version": 1, "windows": windows, "tileTree": tiles, "focusedTaskId": focused,
        "tileTreeRect": { "x": 0.03, "y": 0.15, "w": 0.94, "h": 0.7 },
    });
    match serde_json::from_value::<SerializedWorkspace>(workspace) {
        Ok(workspace) => {
            app.host.save_workspace_for_project(PROJECT, workspace);
            restore_workspace_for_project(app, PROJECT);
        }
        Err(error) => tracing::error!(%error, "the layout does not read"),
    }
}

/// What is beside the windows. A click in it closes the front window.
#[component]
fn Behind() -> Element {
    let app = use_example_app();
    let open = move |task_id: &'static str| {
        let host = app.host.clone();
        move |_| host.set_detail_task_id(Some(task_id))
    };
    rsx! {
        div {
            class: "fixed inset-0 left-16 p-2 flex gap-2 items-start text-sm",
            "data-dismiss-layer": "board",
            for task_id in ["middleware", "client", "login"] {
                button {
                    key: "{task_id}",
                    class: "rounded border border-edge px-2 py-1",
                    onclick: open(task_id),
                    {task_id}
                }
            }
        }
        WindowLayer {}
    }
}

#[component]
fn Floating() -> Element {
    let app = use_example_app();
    use_hook(|| {
        let windows = [
            saved("middleware", "task-detail", "floating", 0.05, 0.05, 0.5),
            saved("client", "task-detail", "floating", 0.3, 0.2, 0.5),
        ];
        restore(&app, &windows, &Value::Null, "client");
    });
    rsx! {
        Behind {}
    }
}

#[component]
fn Tiled() -> Element {
    let app = use_example_app();
    use_hook(|| {
        let windows = [
            saved("middleware", "task-detail", "tiled", 0.03, 0.15, 0.47),
            saved("client", "task-detail", "tiled", 0.5, 0.15, 0.47),
        ];
        let leaf = |task_id: &str| json!({ "kind": "leaf", "taskId": task_id });
        let tiles = json!({
            "kind": "split", "direction": "horizontal", "sizes": [0.5, 0.5],
            "children": [leaf("middleware"), leaf("client")],
        });
        restore(&app, &windows, &tiles, "middleware");
    });
    rsx! {
        Behind {}
    }
}

#[component]
fn Conversation() -> Element {
    let app = use_example_app();
    use_hook(|| {
        let windows = [saved(
            "session",
            "conversation",
            "floating",
            0.18,
            0.15,
            0.64,
        )];
        restore(&app, &windows, &Value::Null, "session");
    });
    rsx! {
        Behind {}
    }
}

/// A layer like the Command Terminal's, whose windows always fill it.
#[component]
fn ArrangedByHost() -> Element {
    let app = use_example_app();
    let manager = app.layers.command.clone();
    use_hook(|| {
        if !manager.get().windows.is_empty() {
            return;
        }
        let open = |slot: &str| {
            manager.open_window(OpenWindow {
                anchor: slot.to_owned(),
                title: slot.to_owned(),
                ..OpenWindow::default()
            })
        };
        let windows = ["slot-1", "slot-2", "slot-3"].map(open);
        manager.arrange_tiles(&windows);
    });
    let layer = WindowManagerLayerOptions {
        min_size: ContainerSize {
            width: 300.0,
            height: 200.0,
        },
        host_arranged: true,
        ..WindowManagerLayerOptions::default()
    };
    rsx! {
        WindowManagerLayer {
            manager,
            layer,
            portal_host_id: "command-window-layer-root",
            overlay_test_id: "command-window-overlay",
            overlay_class_name: "fixed left-16 right-0 top-10 bottom-9 z-40 pointer-events-none",
        }
    }
}
