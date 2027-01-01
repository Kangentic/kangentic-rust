//! The windows of the conversations the graph opens, over the map: `KnowledgeGraphDetailLayer.tsx`.
//!
//! The board's layer is under the graph, and a graph in a window of its own has no board. So each of the two draws this.

use dioxus::prelude::*;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_window_manager::WindowManagerLayer;
use kangentic_ui_window_manager::bridge::use_click_outside_to_close::{
    DismissScope, use_click_outside_to_close,
};
use kangentic_ui_window_manager::context::{RevealTask, WindowManagerLayerOptions};
use kangentic_ui_window_manager::dnd::use_window_resize::{
    DEFAULT_MIN_HEIGHT_PX, DEFAULT_MIN_WIDTH_PX,
};
use kangentic_ui_window_manager::store::geometry::ContainerSize;

use crate::app::use_knowledge_graph_app;
use crate::knowledge_graph_chat::open_knowledge_graph_conversation::close_knowledge_graph_conversations_for_other_project;

#[component]
fn KnowledgeGraphDetailBridge() -> Element {
    use_click_outside_to_close(DismissScope::KnowledgeGraph);
    let app = use_knowledge_graph_app();
    // The project of the map and not the open one, which a window of its own does not know.
    let project_id = use_store(app.graph.store(), |state| {
        state
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.project_id.clone())
    });
    use_effect_on(project_id, move |project_id| {
        close_knowledge_graph_conversations_for_other_project(&app.windows, project_id.as_deref());
    });
    rsx! {}
}

#[component]
pub fn KnowledgeGraphDetailLayer(
    /// Above the status bar, where there is one.
    bottom_inset_class: &'static str,
    /// Beside the rail, where there is one.
    left_inset_class: &'static str,
    /// How a conversation shows its task. Without it, it offers none.
    onrevealtask: Option<Callback<RevealTask>>,
) -> Element {
    let app = use_knowledge_graph_app();
    let layer = WindowManagerLayerOptions {
        min_size: ContainerSize {
            width: DEFAULT_MIN_WIDTH_PX,
            height: DEFAULT_MIN_HEIGHT_PX,
        },
        reveal_task_detail: onrevealtask,
        ..WindowManagerLayerOptions::default()
    };
    rsx! {
        WindowManagerLayer {
            manager: app.windows.clone(),
            layer,
            portal_host_id: "knowledge-graph-detail-layer-root",
            overlay_test_id: "knowledge-graph-detail-overlay",
            // Between the windows the pointer reaches the map.
            overlay_class_name: "fixed {left_inset_class} right-0 top-10 {bottom_inset_class} z-[43] pointer-events-none",
            bridges: rsx! {
                KnowledgeGraphDetailBridge {}
            },
        }
    }
}
