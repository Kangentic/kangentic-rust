//! The fifteen marks that say what an agent, a terminal or a workflow does. The caller gives the color.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::core::{AttributeValue, queue_effect};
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
    #[props(extends = GlobalAttributes)] mut attributes: Vec<Attribute>,
    children: Option<Element>,
) -> Element {
    let group = use_element_ref();
    let has_name = |attribute: &Attribute| {
        attribute.name == "aria-label" && !matches!(attribute.value, AttributeValue::None)
    };
    let is_labelled = label.is_some() || children.is_some() || attributes.iter().any(has_name);
    // The mark says these itself.
    attributes
        .retain(|attribute| !["aria-hidden", "data-mark", "data-rest", "role"].contains(&attribute.name));
    // After every drawing: a class of the caller's can start its motion again. The look at its motion makes the
    // browser work out all styles, so it waits for the frame that does so anyway. No picture shows before that.
    let waits = use_hook(|| Rc::new(Cell::new(false)));
    queue_effect({
        let group = group.clone();
        move || {
            if waits.replace(true) {
                return;
            }
            page::next_frame(move || {
                waits.set(false);
                if let Some(group) = group.get() {
                    anchor_motion_to_timeline(&group);
                }
            });
        }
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
