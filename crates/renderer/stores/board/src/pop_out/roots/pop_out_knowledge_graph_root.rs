use dioxus::prelude::*;

use crate::pop_out::app::use_pop_out_app;

#[component]
pub fn PopOutKnowledgeGraphRoot() -> Element {
    let app = use_pop_out_app();
    rsx! {
        div { class: "flex-1 min-h-0 flex flex-col", "data-dismiss-layer": "knowledge-graph",
            {app.screens.knowledge_graph()}
            {app.screens.knowledge_graph_detail_layer("bottom-0", "left-0")}
        }
    }
}
