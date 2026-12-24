//! The fifteen marks that say what an agent, a terminal or a workflow does. The caller gives the color.

use dioxus::prelude::*;
use web_sys::Element as WebElement;

pub use crate::marks::{ACTIVITY_MARK_NAMES, ActivityMarkName};
use crate::page::{self, use_element_ref};

/// Every mark turns and blinks in step with the others, whenever it came.
fn anchor_motion_to_timeline(group: &WebElement) {
    for moving in page::all_in(group, ".kng-march, .kng-spin, .kng-blink") {
        page::start_animations_together(&moving);
    }
}

/// One mark. A screen reader skips it unless it has a `label` or children.
#[component]
pub fn ActivityMark(
    mark: ActivityMarkName,
    #[props(default = 24.0)] size: f64,
    #[props(default = 2.0)] stroke_width: f64,
    class: Option<String>,
    label: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Option<Element>,
) -> Element {
    let group = use_element_ref();
    let is_labelled = label.is_some() || children.is_some();
    // Its shapes are new elements when the mark changes.
    use_effect({
        let group = group.clone();
        use_reactive!(|mark| {
            let _ = mark;
            if let Some(group) = group.get() {
                anchor_motion_to_timeline(&group);
            }
        })
    });
    rsx! {
        svg {
            view_box: "0 0 24 24",
            width: "{size}",
            height: "{size}",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "{stroke_width}",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            class,
            "aria-label": label,
            "data-mark": mark.as_str(),
            "data-rest": mark.rest(),
            role: if is_labelled { "img" },
            "aria-hidden": if !is_labelled { "true" },
            ..attributes,
            g {
                style: "pointer-events:none",
                onmounted: move |event| group.keep(&event),
                dangerous_inner_html: mark.shapes(),
            }
            {children}
        }
    }
}
