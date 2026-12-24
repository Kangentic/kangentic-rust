use dioxus::prelude::*;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::EXTERNAL_LINK;
use kangentic_ui_kit::link::use_core;

use crate::messages::open_external;

/// Opens a page in the default browser.
#[component]
pub fn ExternalLinkButton(
    #[props(into)] label: String,
    #[props(into)] url: String,
    #[props(default)] full_width: bool,
    test_id: Option<String>,
) -> Element {
    let core = use_core();
    let width = if full_width {
        "w-full"
    } else {
        "w-fit max-w-full self-start"
    };
    rsx! {
        button {
            r#type: "button",
            "data-testid": test_id,
            onclick: move |_| open_external(&core, url.clone()),
            class: "{width} flex items-center gap-1 rounded-md border border-edge/50 bg-surface-hover/30 px-2.5 py-1.5 text-xs text-fg-secondary hover:bg-surface-hover hover:text-fg hover:border-edge transition-colors cursor-pointer",
            span { class: "truncate", {label} }
            Icon { icon: EXTERNAL_LINK, size: 11.0, class: "ml-auto shrink-0 opacity-60" }
        }
    }
}
