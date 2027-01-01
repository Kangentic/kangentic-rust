//! The marks of agents and of the platforms an artifact can live on. The caller gives the color.

use dioxus::prelude::*;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{BOT, LINK_HORIZONTAL};

use crate::marks::{AGENT_MARKS, ARTIFACT_PLATFORM_MARKS, VendorMark, mark_of};

#[component]
fn VendorMarkSvg(mark: VendorMark, size: f64, label: Option<String>) -> Element {
    let root = mark.root.iter();
    let root: Vec<Attribute> = root
        .map(|(name, value)| Attribute::new(name, *value, None, false))
        .collect();
    rsx! {
        svg {
            width: "{size}",
            height: "{size}",
            view_box: mark.view_box,
            role: if label.is_some() { "img" },
            "aria-hidden": if label.is_none() { "true" },
            "aria-label": label,
            class: "flex-shrink-0",
            dangerous_inner_html: mark.shapes,
            ..root,
        }
    }
}

/// An agent's own mark, by the name of its adapter. A robot stands in for one that has none.
#[component]
pub fn AgentLogo(
    agent: String,
    #[props(default = 18.0)] size: f64,
    label: Option<String>,
) -> Element {
    let label = label.filter(|label| !label.is_empty());
    match mark_of(&AGENT_MARKS, &agent) {
        Some(mark) => rsx! {
            VendorMarkSvg { mark, size, label }
        },
        None => rsx! {
            Icon { icon: BOT, size, label }
        },
    }
}

/// An artifact platform's own mark. A link stands in for one that has none.
#[component]
pub fn ArtifactPlatformLogo(
    platform_id: Option<String>,
    #[props(default = 14.0)] size: f64,
    label: Option<String>,
) -> Element {
    let label = label.filter(|label| !label.is_empty());
    match platform_id.and_then(|id| mark_of(&ARTIFACT_PLATFORM_MARKS, &id)) {
        Some(mark) => rsx! {
            VendorMarkSvg { mark, size, label }
        },
        None => rsx! {
            Icon { icon: LINK_HORIZONTAL, size, class: "flex-shrink-0", label }
        },
    }
}
