//! What the path above a workflow gives up when its row gets narrow: first the word of where the person came from,
//! then "Workflows".

use dioxus::prelude::*;
use kangentic_ui_board::toolbar::toolbar_collapse::choose_collapse_step;
use kangentic_ui_common::page::{self, ElementRef, SizeWatch};
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::{Screens, use_effect_on};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{Element as WebElement, HtmlElement, MutationObserver, MutationObserverInit};

use crate::detail::workflow_breadcrumb::{
    BREADCRUMB_STEP_COUNT, CRUMB_STEP_ATTRIBUTE, breadcrumb_name_room, breadcrumb_step_attributes,
};

/// On the word of the first crumb, and on the item with the workflow's name.
pub const CRUMB_ORIGIN_WORD_ATTRIBUTE: &str = "data-crumb-origin-word";
pub const CRUMB_NAME_ATTRIBUTE: &str = "data-crumb-name";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BreadcrumbCollapse {
    pub step: usize,
    /// The word of the first crumb is too long for its own limit.
    pub is_origin_cut: bool,
}

#[derive(Default)]
struct Measurement {
    /// The width of the group at each step, without the name.
    costs: Vec<f64>,
    name_room: f64,
    is_origin_cut: bool,
}

fn apply_step_attributes(nav: &WebElement, step: usize) {
    for (name, value) in breadcrumb_step_attributes(step) {
        // Fails only for a name that is none.
        let _ = match value {
            Some(value) => nav.set_attribute(name, &value),
            None => nav.remove_attribute(name),
        };
    }
}

fn marked(nav: &WebElement, attribute: &str) -> Option<WebElement> {
    nav.query_selector(&format!("[{attribute}]")).ok().flatten()
}

fn set_size(group: &HtmlElement, flex: &str, width: &str) {
    let style = group.style();
    let _ = style.set_property("flex", flex);
    let _ = style.set_property("width", width);
}

fn measure(nav: &WebElement, group: &HtmlElement) -> Measurement {
    let name = marked(nav, CRUMB_NAME_ATTRIBUTE);
    let origin_word = marked(nav, CRUMB_ORIGIN_WORD_ATTRIBUTE);
    let mut name_width = 0.0;
    set_size(group, "none", "max-content");
    let costs = (0..BREADCRUMB_STEP_COUNT).map(|step| {
        apply_step_attributes(nav, step);
        name_width = name
            .as_ref()
            .map_or(0.0, |name| name.get_bounding_client_rect().width());
        (group.get_bounding_client_rect().width() - name_width).ceil()
    });
    let costs = costs.collect();
    apply_step_attributes(nav, 0);
    let is_origin_cut = origin_word.is_some_and(|word| word.scroll_width() > word.client_width());
    set_size(group, "", "");
    Measurement {
        costs,
        name_room: breadcrumb_name_room(name_width),
        is_origin_cut,
    }
}

fn padding(element: &WebElement) -> f64 {
    let style = page::window().and_then(|window| window.get_computed_style(element).ok().flatten());
    let side = |property: &str| {
        let value = style.as_ref()?.get_property_value(property).ok()?;
        value.trim_end_matches("px").parse::<f64>().ok()
    };
    side("padding-left").unwrap_or_default() + side("padding-right").unwrap_or_default()
}

/// The first step the path fits at in the element around it, measured again when that gets another width or text.
#[must_use]
pub fn use_breadcrumb_collapse(nav: &ElementRef) -> BreadcrumbCollapse {
    let mut collapse = use_signal(BreadcrumbCollapse::default);
    let mut measurement = use_hook(|| CopyValue::new(Measurement::default()));
    let nav = nav.clone();
    use_effect_on((), move |()| {
        let nav = nav.get()?;
        let group = nav.parent_element()?.dyn_into::<HtmlElement>().ok()?;
        let mut show = move |next: BreadcrumbCollapse| {
            if *collapse.peek() != next {
                collapse.set(next);
            }
        };
        let choose = {
            let group = group.clone();
            move || {
                let measured = measurement.read();
                let available = f64::from(group.client_width()) - padding(&group);
                show(BreadcrumbCollapse {
                    step: choose_collapse_step(&measured.costs, available, measured.name_room),
                    is_origin_cut: measured.is_origin_cut,
                });
            }
        };
        let mut again = {
            let (group, mut choose) = (group.clone(), choose.clone());
            move || {
                let rendered = nav.get_attribute(CRUMB_STEP_ATTRIBUTE);
                let rendered = rendered
                    .and_then(|step| step.parse().ok())
                    .unwrap_or_default();
                measurement.set(measure(&nav, &group));
                apply_step_attributes(&nav, rendered);
                choose();
            }
        };
        again();
        let sizes = SizeWatch::new(choose);
        if let Some(sizes) = &sizes {
            sizes.watch(&group);
        }
        let screens = Screens::here();
        let changed = Closure::<dyn FnMut()>::new(move || {
            let _screens = screens.enter();
            again();
        });
        let observer = MutationObserver::new(changed.as_ref().unchecked_ref()).ok()?;
        let what = MutationObserverInit::new();
        what.set_child_list(true);
        what.set_character_data(true);
        what.set_subtree(true);
        // Fails only when it is told to watch nothing.
        let _ = observer.observe_with_options(&group, &what);
        Some(Subscription::new(move || {
            observer.disconnect();
            drop((sizes, changed));
        }))
    });
    collapse()
}
