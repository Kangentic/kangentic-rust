use dioxus::prelude::*;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::CHEVRON_DOWN;

/// Says that a pill stands for several and opens a list of them.
#[component]
pub fn StackChevron() -> Element {
    rsx! {
        Icon { icon: CHEVRON_DOWN, size: 12.0, class: "flex-shrink-0", "data-stacked-pill": "true" }
    }
}
