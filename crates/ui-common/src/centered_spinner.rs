use dioxus::prelude::*;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::LOADER_CIRCLE;

use crate::outside::use_outside;

/// A spinner in the middle of its space. It shows only when the wait is not over at once.
#[component]
pub fn CenteredSpinner(
    test_id: Option<String>,
    #[props(default = "h-full".to_owned())] class: String,
) -> Element {
    let waited = use_outside().use_spinner_wait();
    rsx! {
        div {
            class: "flex items-center justify-center {class}",
            "aria-busy": "true",
            "data-testid": test_id,
            if waited {
                Icon { icon: LOADER_CIRCLE, size: 20.0, class: "animate-spin text-fg-muted" }
            }
        }
    }
}
