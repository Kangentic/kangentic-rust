use dioxus::prelude::*;

use crate::pop_out::app::use_pop_out_app;

#[component]
pub fn PopOutWorkflowsRoot() -> Element {
    let app = use_pop_out_app();
    app.windows.use_workflows_detail_ownership();
    rsx! {
        div { class: "flex-1 min-h-0 flex flex-col", "data-dismiss-layer": "workflows",
            {app.screens.workflows_page_body()}
            {app.screens.workflows_detail_layer("left-0 bottom-0")}
        }
    }
}
