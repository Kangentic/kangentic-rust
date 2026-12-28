//! The task windows over the Workflows page, in the app's window and in the page's own.

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::sessions::SetFocused;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores_board::pop_out::app::use_pop_out_app;
use kangentic_ui_stores_board::pop_out::read_descriptor::read_pop_out_descriptor;
use kangentic_ui_stores_board::screen::{SESSIONS, use_effect_on, use_shown};
use kangentic_ui_stores_board::sessions::find_session_for_task;
use kangentic_ui_window_manager::bridge::use_click_outside_to_close::{
    DismissScope, use_click_outside_to_close,
};
use kangentic_ui_window_manager::dnd::use_window_resize::{DEFAULT_MIN_HEIGHT_PX, DEFAULT_MIN_WIDTH_PX};
use kangentic_ui_window_manager::store::geometry::ContainerSize;
use kangentic_ui_window_manager::store::monitor_anchor::parse_monitor_anchor;
use kangentic_ui_window_manager::{TaskDetailRenderInput, WindowManagerLayer, WindowManagerLayerOptions};

use crate::app::use_workflows_app;

/// Closes the windows on a press beside them. In a window of its own it also tells the main process which terminals
/// are in view. The app's window has the board's bridge for that.
#[component]
fn WorkflowsDetailBridge() -> Element {
    use_click_outside_to_close(DismissScope::Workflows);
    let app = use_workflows_app();
    let windows = use_store(app.windows.store(), |state| state.windows.clone());
    let sessions = use_shown(&SESSIONS, (), |state, ()| state.sessions.clone());
    let pop_out = use_pop_out_app();
    let is_detached = read_pop_out_descriptor(&*pop_out.page).is_some();
    use_effect_on(
        (windows, sessions, is_detached),
        move |(windows, sessions, is_detached)| {
            if !is_detached {
                return;
            }
            let mut session_ids: Vec<String> = Vec::new();
            for window in windows.values() {
                let Some(detail) = parse_monitor_anchor(&window.anchor) else {
                    continue;
                };
                let session = find_session_for_task(sessions, detail.task_id);
                let new = session.filter(|session| !session_ids.contains(&session.id));
                session_ids.extend(new.map(|session| session.id.clone()));
            }
            drop(app.board.ask(SetFocused { session_ids }));
        },
    );
    VNode::empty()
}

/// `inset_class` holds the page's edges, so a window never covers the rail or the status bar.
#[component]
pub fn WorkflowsDetailLayer(inset_class: String) -> Element {
    let app = use_workflows_app();
    let others = app.others.clone();
    let draw = use_callback(move |input: TaskDetailRenderInput| others.monitor_detail_content(input));
    let layer = WindowManagerLayerOptions {
        min_size: ContainerSize {
            width: DEFAULT_MIN_WIDTH_PX,
            height: DEFAULT_MIN_HEIGHT_PX,
        },
        render_task_detail: Some(draw),
        ..WindowManagerLayerOptions::default()
    };
    rsx! {
        WindowManagerLayer {
            manager: app.windows.clone(),
            layer,
            portal_host_id: "workflows-detail-layer-root",
            overlay_test_id: "workflows-detail-overlay",
            overlay_class_name: "fixed right-0 top-10 z-[43] pointer-events-none {inset_class}",
            bridges: rsx! {
                WorkflowsDetailBridge {}
            },
        }
    }
}
