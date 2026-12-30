//! The fifteen marks that say what an agent, a terminal or a workflow does. The caller gives the color.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::core::{AttributeValue, queue_effect};
use dioxus::prelude::*;
use web_sys::Element as WebElement;

pub use crate::marks::{ACTIVITY_MARK_NAMES, ActivityMarkName};
use crate::page::{self, SeenWatch, use_element_ref};

/// Every mark turns and blinks in step with the others, whenever it came.
fn anchor_motion_to_timeline(group: &WebElement) {
    for moving in page::all_in(group, ".kng-march, .kng-spin, .kng-blink") {
        page::start_animations_together(&moving);
    }
}

/// Lets the mark move only while it is in view. Beside 80 agents most marks are outside the picture, or cut off by the strip
/// or the column they are in. A single one that turns there makes the browser sort all layers of the page again for every
/// frame. The motion starts again when the mark comes back, and in step, because it is held to the page's time.
fn rest_out_of_view(group: &WebElement) -> Option<SeenWatch> {
    let mark = group.parent_element()?;
    let watched = mark.clone();
    let watch = SeenWatch::new(move |is_seen| {
        // Fails only for a name that is none. `app.css` has the rest of a mark with it.
        let _ = watched.toggle_attribute_with_force("data-out-of-view", !is_seen);
    })?;
    watch.watch(&mark);
    Some(watch)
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
    attributes.retain(|attribute| {
        !["aria-hidden", "data-mark", "data-rest", "role"].contains(&attribute.name)
    });
    // The look at its motion makes the browser work out all styles, and an agent's news draws its mark again for another
    // label alone. So it is for a drawing that can start the motion, and waits for the frame that works them out anyway.
    // No picture shows before that. What starts it from outside, as a panel that shows again does, the browser says.
    let drawn = use_hook(|| Rc::new(RefCell::new(None)));
    let look = Some((mark, class.clone()));
    if *drawn.borrow() != look {
        drawn.replace(look);
        let group = group.clone();
        queue_effect(move || {
            page::next_frame(move || {
                if let Some(shapes) = group.get() {
                    anchor_motion_to_timeline(&shapes);
                }
            });
        });
    }
    let rest = use_hook(|| Rc::new(RefCell::new(None)));
    let started = group.clone();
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
            onanimationstart: move |_| {
                if let Some(group) = started.get() {
                    anchor_motion_to_timeline(&group);
                }
            },
            ..attributes,
            g {
                style: "pointer-events:none",
                onmounted: move |event| {
                    group.keep(&event);
                    let watch = group.get().and_then(|shapes| rest_out_of_view(&shapes));
                    let _before = rest.replace(watch);
                },
                dangerous_inner_html: mark.shapes(),
            }
            {children}
        }
    }
}
