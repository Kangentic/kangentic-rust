use dioxus::prelude::*;
use kangentic_ui_kit::{Icon, IconData};

use super::app::use_pop_out_app;
use super::pop_out_window_controls::{PopOutWindowControls, os_title_bar_class};

#[component]
pub fn PopOutTitleBar(icon: IconData, title: String) -> Element {
    let app = use_pop_out_app();
    let os_class = os_title_bar_class(app.is_mac);
    let text = title.clone();
    let shown_title = Box::new(move |tip: Vec<Attribute>| {
        rsx! {
            span { class: "text-sm font-semibold text-fg-secondary truncate", ..tip, "{text}" }
        }
    });
    rsx! {
        div { class: "relative h-10 border-b border-edge flex items-center gap-3 select-none flex-shrink-0 px-3 {os_class}",
            div { class: "flex items-center gap-1.5 min-w-0 flex-1",
                Icon { icon, size: 16.0, class: "text-fg-muted flex-shrink-0" }
                {app.screens.tooltip(title, shown_title)}
            }
            PopOutWindowControls {}
        }
    }
}
