use dioxus::prelude::*;

use crate::pop_out::app::use_pop_out_app;

#[component]
pub fn PopOutMonitorRoot() -> Element {
    let app = use_pop_out_app();
    app.windows.use_monitor_detail_ownership();
    rsx! {
        div { class: "flex-1 min-h-0 flex flex-col", "data-dismiss-layer": "monitor",
            {app.screens.monitor()}
            {app.screens.monitor_detail_layer("left-0")}
        }
    }
}
