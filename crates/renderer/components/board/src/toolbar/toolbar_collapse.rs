//! What the toolbar's controls give up when the row gets narrow, and in which order.
//!
//! The row carries a step in its attributes, and the classes here follow those.

use dioxus::prelude::*;
use kangentic_ui_common::page::{self, ElementRef, SizeWatch};
use kangentic_ui_common::pickers::toolbar_search_filter::ToolbarControlCollapse;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::{Screens, use_effect_on};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{Element as WebElement, HtmlElement, MutationObserver, MutationObserverInit};

pub const TOOLBAR_ROW_CLASS: &str = "@container group/toolbar";
pub const TOOLBAR_COLLAPSE_STEP_COUNT: usize = 5;
pub const TOOLBAR_SEARCH_ROOM_PX: f64 = 152.0;
pub const TOOLBAR_SEARCH_ATTRIBUTE: &str = "data-toolbar-search";
pub(crate) const COLLAPSE_STEP_ATTRIBUTE: &str = "data-collapse-step";

/// The first step whose width leaves the search its room, or the last one.
#[must_use]
pub fn choose_collapse_step(costs: &[f64], available: f64, search_room: f64) -> usize {
    costs
        .iter()
        .position(|cost| cost + search_room <= available)
        .unwrap_or_else(|| costs.len().saturating_sub(1))
}

#[must_use]
pub const fn filters_collapsed(step: usize) -> bool {
    step >= 1
}

#[must_use]
pub const fn switcher_collapsed(step: usize) -> bool {
    step >= 2
}

#[must_use]
pub const fn primary_collapsed(step: usize) -> bool {
    step >= 3
}

#[must_use]
pub const fn terminal_tightened(step: usize) -> bool {
    step >= 4
}

/// The attributes of the row at this step, `None` for one it does not have.
#[must_use]
pub fn collapse_step_attributes(
    step: usize,
) -> [(&'static str, Option<String>); TOOLBAR_COLLAPSE_STEP_COUNT] {
    let mark = |is_on: bool| is_on.then(String::new);
    [
        (COLLAPSE_STEP_ATTRIBUTE, Some(step.to_string())),
        ("data-collapse-filters", mark(filters_collapsed(step))),
        ("data-collapse-switcher", mark(switcher_collapsed(step))),
        ("data-collapse-primary", mark(primary_collapsed(step))),
        ("data-collapse-terminal", mark(terminal_tightened(step))),
    ]
}

fn apply_step_attributes(row: &WebElement, step: usize) {
    for (name, value) in collapse_step_attributes(step) {
        // Fails only for a name that is none.
        let _ = match value {
            Some(value) => row.set_attribute(name, &value),
            None => row.remove_attribute(name),
        };
    }
}

fn pixels(element: &WebElement, property: &str) -> f64 {
    let style = page::window().and_then(|window| window.get_computed_style(element).ok().flatten());
    let value = style.and_then(|style| style.get_property_value(property).ok());
    let value = value.and_then(|value| value.trim_end_matches("px").parse().ok());
    value.unwrap_or_default()
}

fn set_style(element: Option<&HtmlElement>, property: &str, value: &str) {
    if let Some(element) = element {
        let _ = element.style().set_property(property, value);
    }
}

/// How wide the row's controls are at each step, with no room for the search.
fn measure_step_costs(row: &WebElement) -> Vec<f64> {
    let selector = format!("[{TOOLBAR_SEARCH_ATTRIBUTE}]");
    let search = row.query_selector(&selector).ok().flatten();
    let search = search.and_then(|search| search.dyn_into::<HtmlElement>().ok());
    let group = search.as_ref().and_then(|search| search.parent_element());
    let group = group.filter(|group| group != row);
    let group = group.and_then(|group| group.dyn_into::<HtmlElement>().ok());
    let content_left = row.get_bounding_client_rect().left() + pixels(row, "padding-left");
    set_style(search.as_ref(), "flex", "0 0 0px");
    // WebKit makes the group as wide as the search would like to be, where Chromium goes by the search's basis.
    set_style(search.as_ref(), "max-width", "0");
    set_style(group.as_ref(), "flex", "none");
    let costs = (0..TOOLBAR_COLLAPSE_STEP_COUNT).map(|step| {
        apply_step_attributes(row, step);
        row.last_element_child().map_or(0.0, |last| {
            let right = last.get_bounding_client_rect().right();
            (right + pixels(&last, "margin-right") - content_left).ceil()
        })
    });
    let costs = costs.collect();
    set_style(search.as_ref(), "flex", "");
    set_style(search.as_ref(), "max-width", "");
    set_style(group.as_ref(), "flex", "");
    costs
}

/// The first step the row fits at, measured again when it gets another width or another text.
#[must_use]
pub fn use_toolbar_collapse_step(row: &ElementRef) -> usize {
    let mut step = use_signal(|| 0);
    let mut costs = use_hook(|| CopyValue::new(Vec::new()));
    let row = row.clone();
    use_effect_on((), move |()| {
        let row = row.get()?;
        let choose = {
            let row = row.clone();
            move || {
                let padding = pixels(&row, "padding-left") + pixels(&row, "padding-right");
                let available = f64::from(row.client_width()) - padding;
                let next = choose_collapse_step(&costs.read(), available, TOOLBAR_SEARCH_ROOM_PX);
                if *step.peek() != next {
                    step.set(next);
                }
            }
        };
        let measure = {
            let (row, mut choose) = (row.clone(), choose.clone());
            move || {
                let rendered = row.get_attribute(COLLAPSE_STEP_ATTRIBUTE);
                let rendered = rendered
                    .and_then(|step| step.parse().ok())
                    .unwrap_or_default();
                costs.set(measure_step_costs(&row));
                apply_step_attributes(&row, rendered);
                choose();
            }
        };
        let mut first = measure.clone();
        first();
        let sizes = SizeWatch::new(choose);
        if let Some(sizes) = &sizes {
            sizes.watch(&row);
        }
        let screens = Screens::here();
        let mut again = measure;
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
        let _ = observer.observe_with_options(&row, &what);
        Some(Subscription::new(move || {
            observer.disconnect();
            drop((sizes, changed));
        }))
    });
    step()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolbarCollapseClasses {
    pub filter_control: ToolbarControlCollapse,
    pub view_switcher_label: &'static str,
    pub view_switcher_icon: &'static str,
    pub view_switcher_spacing: &'static str,
    pub primary_action: ToolbarControlCollapse,
    pub command_terminal_control: ToolbarControlCollapse,
    pub prompts_chevron: &'static str,
    pub divider: &'static str,
}

pub const TOOLBAR_COLLAPSE: ToolbarCollapseClasses = ToolbarCollapseClasses {
    filter_control: ToolbarControlCollapse {
        button: "shrink-0 justify-center px-3 group-data-[collapse-filters]/toolbar:w-9 group-data-[collapse-filters]/toolbar:h-[34px] group-data-[collapse-filters]/toolbar:px-0",
        label: "group-data-[collapse-filters]/toolbar:hidden",
        button_with_count: Some(
            "shrink-0 justify-center px-3 group-data-[collapse-filters]/toolbar:h-[34px] group-data-[collapse-filters]/toolbar:px-2",
        ),
    },
    view_switcher_label: "group-data-[collapse-switcher]/toolbar:hidden",
    view_switcher_icon: "hidden items-center h-5 group-data-[collapse-switcher]/toolbar:flex",
    view_switcher_spacing: "px-3 gap-1.5 group-data-[collapse-switcher]/toolbar:px-1 group-data-[collapse-switcher]/toolbar:gap-0.5",
    primary_action: ToolbarControlCollapse {
        button: "shrink-0 justify-center px-3 group-data-[collapse-primary]/toolbar:w-9 group-data-[collapse-primary]/toolbar:h-[34px] group-data-[collapse-primary]/toolbar:px-0",
        label: "group-data-[collapse-primary]/toolbar:hidden",
        button_with_count: None,
    },
    command_terminal_control: ToolbarControlCollapse {
        button: "shrink-0 justify-center px-3 group-data-[collapse-filters]/toolbar:px-2 group-data-[collapse-terminal]/toolbar:px-1.5",
        label: "group-data-[collapse-filters]/toolbar:hidden",
        button_with_count: None,
    },
    prompts_chevron: "shrink-0 w-7 group-data-[collapse-terminal]/toolbar:w-5",
    divider: "h-5 shrink-0 w-px mx-2.5 bg-edge/50 group-data-[collapse-primary]/toolbar:w-0 group-data-[collapse-primary]/toolbar:mx-1 group-data-[collapse-primary]/toolbar:bg-transparent",
};

/// The backlog's row, whose main button is wider.
pub const BACKLOG_TOOLBAR_COLLAPSE: ToolbarCollapseClasses = ToolbarCollapseClasses {
    primary_action: ToolbarControlCollapse {
        button: "shrink-0 justify-center px-4 group-data-[collapse-primary]/toolbar:w-9 group-data-[collapse-primary]/toolbar:h-[34px] group-data-[collapse-primary]/toolbar:px-0",
        label: "group-data-[collapse-primary]/toolbar:hidden",
        button_with_count: None,
    },
    ..TOOLBAR_COLLAPSE
};
