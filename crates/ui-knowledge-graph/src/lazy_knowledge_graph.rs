//! The graph inside the boundary that catches its errors: `LazyKnowledgeGraph.tsx`.
//!
//! Its code is loaded when it is first opened, with the notice of a read until then. The original starts that when the
//! pointer comes over its button. Here the code comes out of the program, in milliseconds, so it needs no head start.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::chunk;
use kangentic_ui_common::chunk_loader::{Chunk, Loaded};
use kangentic_ui_common::panel_error_boundary::PanelErrorBoundary;
use kangentic_ui_windows::context::RevealTask;

use crate::knowledge_graph_body::KnowledgeGraphBody;
use crate::knowledge_graph_reading_notice::KnowledgeGraphReadingNotice;

static GRAPH: Chunk<Given> = chunk!("graph", draw_graph: Given);

#[derive(Clone, PartialEq)]
struct Given {
    onchooseansweragent: Option<EventHandler<()>>,
    onrevealtask: Option<EventHandler<RevealTask>>,
    onopensettings: Option<EventHandler<()>>,
}

fn draw_graph(given: Given) -> Element {
    rsx! {
        KnowledgeGraphBody {
            onchooseansweragent: given.onchooseansweragent,
            onrevealtask: given.onrevealtask,
            onopensettings: given.onopensettings,
        }
    }
}

#[component]
pub fn LazyKnowledgeGraph(
    onchooseansweragent: Option<EventHandler<()>>,
    onrevealtask: Option<EventHandler<RevealTask>>,
    onopensettings: Option<EventHandler<()>>,
) -> Element {
    let given = Given {
        onchooseansweragent,
        onrevealtask,
        onopensettings,
    };
    rsx! {
        PanelErrorBoundary {
            panel: "Knowledge Graph",
            message: t!("Failed to load the Knowledge Graph"),
            Loaded { chunk: &GRAPH, given, waits: rsx! { KnowledgeGraphReadingNotice {} } }
        }
    }
}
