//! The notices in the middle of the screen: `KnowledgeGraphReadingNotice.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::LOADER_CIRCLE;

const NOTICE_FRAME_CLASS: &str = "flex-1 min-h-0 flex items-center justify-center p-8";

#[component]
fn NoticeText(icon: Element, title: String, body: String) -> Element {
    rsx! {
        div { class: "max-w-md text-center",
            div { class: "flex justify-center text-fg-muted mb-3", "aria-hidden": "true", {icon} }
            div { class: "text-sm font-semibold text-fg mb-1", {title} }
            p { class: "text-sm text-fg-muted", {body} }
        }
    }
}

#[component]
pub fn CenteredNotice(icon: Element, title: String, body: String) -> Element {
    rsx! {
        div { class: NOTICE_FRAME_CLASS,
            NoticeText { icon, title, body }
        }
    }
}

/// Shown while the snapshot is read, once that has taken a moment.
#[component]
pub fn KnowledgeGraphReadingNotice() -> Element {
    let has_waited = use_outside().use_spinner_wait();
    rsx! {
        div {
            class: NOTICE_FRAME_CLASS,
            "aria-busy": "true",
            "data-testid": "knowledge-graph-reading",
            if has_waited {
                NoticeText {
                    icon: rsx! {
                        Icon { icon: LOADER_CIRCLE, size: 22.0, class: "animate-spin" }
                    },
                    title: t!("Reading the index"),
                    body: t!("Loading what this project has indexed."),
                }
            }
        }
    }
}
