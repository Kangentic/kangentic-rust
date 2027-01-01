//! The graph inside the boundary that catches its errors: `LazyKnowledgeGraph.tsx`.
//!
//! The original loads its code when it is first opened, and shows the notice of a read until then. The port is one
//! program with nothing left to load, so it never waits and `warmKnowledgeGraph` has nothing to do.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::failures::panel_error_boundary::PanelErrorBoundary;
use kangentic_ui_window_manager::context::RevealTask;

use crate::knowledge_graph_body::KnowledgeGraphBody;

#[component]
pub fn LazyKnowledgeGraph(
    onchooseansweragent: Option<EventHandler<()>>,
    onrevealtask: Option<EventHandler<RevealTask>>,
    onopensettings: Option<EventHandler<()>>,
) -> Element {
    rsx! {
        PanelErrorBoundary {
            panel: "Knowledge Graph",
            message: t!("Failed to load the Knowledge Graph"),
            KnowledgeGraphBody { onchooseansweragent, onrevealtask, onopensettings }
        }
    }
}
