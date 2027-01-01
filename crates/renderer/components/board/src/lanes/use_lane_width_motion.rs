//! Moves the board's columns to their new widths when one changes its shape, and gives every empty column one
//! width.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_ui_common::page::{self, ElementRef};
use kangentic_ui_stores_board::screen::{Life, use_effect_on};
use serde_json::{Value, json};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    Element as WebElement, HtmlElement, Node, ResizeObserver, ResizeObserverEntry,
    ResizeObserverSize,
};

use crate::lanes::lane_widths::{
    LANE_COUNT_ATTRIBUTE, LANE_HEADER_ATTRIBUTE, LANE_WIDTH_MOTION_EASING, LANE_WIDTH_MOTION_MS,
    SHRUNK_LANE_WIDTH_PROPERTY,
};
use crate::motion::{ARRIVAL_QUIET_MS, Animation, animate, motion_reduced};

/// The attribute of each column's wrapper, with the column's id.
const LANE_WRAPPER_ATTRIBUTE: &str = "data-lane-wrapper";

/// A width that moved less than this did not move.
const WIDTH_EPSILON_PX: f64 = 0.5;

fn wrappers_in(row: &WebElement) -> Vec<WebElement> {
    page::all_in(row, &format!("[{LANE_WRAPPER_ATTRIBUTE}]"))
}

fn width_of(element: &WebElement) -> f64 {
    element.get_bounding_client_rect().width()
}

/// Whether the page waits for no font.
fn are_loaded(fonts: &JsValue) -> bool {
    let status = js_sys::Reflect::get(fonts, &"status".into());
    status.is_ok_and(|status| status == "loaded")
}

fn first_text(node: &Node) -> Option<Node> {
    if node.node_type() == Node::TEXT_NODE {
        return Some(node.clone());
    }
    let mut child = node.first_child();
    while let Some(node) = child {
        if let Some(text) = first_text(&node) {
            return Some(text);
        }
        child = node.next_sibling();
    }
    None
}

/// A copy of a column's header at its natural width, with a count of 0, which an empty column shows.
fn copy_of(header: &WebElement) -> Option<HtmlElement> {
    let copy = header
        .clone_node_with_deep(true)
        .ok()?
        .dyn_into::<HtmlElement>()
        .ok()?;
    copy.style().set_property("width", "max-content").ok()?;
    let count = copy.query_selector(&format!("[{LANE_COUNT_ATTRIBUTE}]"));
    if let Some(digits) = count.ok().flatten().and_then(|count| first_text(&count)) {
        digits.set_node_value(Some("0"));
    }
    Some(copy)
}

/// Gives every shrunk column the width of the widest header on the board, empty or not.
///
/// It measures copies off to the side, so no column is laid out again. A column drawn as a strip has no header, and
/// keeps the width it had last.
fn equalize_shrunk_lanes(
    row: &WebElement,
    header_widths: &mut IndexMap<String, f64>,
) -> Option<()> {
    let probe = page::document()?
        .create_element("div")
        .ok()?
        .dyn_into::<HtmlElement>()
        .ok()?;
    probe.set_attribute("aria-hidden", "true").ok()?;
    probe.style().set_css_text(
        "position:absolute;left:0;top:0;visibility:hidden;pointer-events:none;width:max-content",
    );
    let mut copies = Vec::new();
    let mut in_row = HashSet::new();
    for wrapper in wrappers_in(row) {
        let lane_id = wrapper.get_attribute(LANE_WRAPPER_ATTRIBUTE);
        let Some(lane_id) = lane_id.filter(|id| !id.is_empty()) else {
            continue;
        };
        in_row.insert(lane_id.clone());
        let header = wrapper.query_selector(&format!("[{LANE_HEADER_ATTRIBUTE}]"));
        let Some(header) = header.ok().flatten() else {
            continue;
        };
        let copy = copy_of(&header)?;
        probe.append_child(&copy).ok()?;
        copies.push((lane_id, wrapper, header, copy));
    }
    row.append_child(&probe).ok()?;
    for (lane_id, wrapper, header, copy) in copies {
        // What the column adds around its header.
        let edges = width_of(&wrapper) - width_of(&header);
        header_widths.insert(lane_id, width_of(&copy) + edges.max(0.0));
    }
    probe.remove();
    header_widths.retain(|lane_id, _| in_row.contains(lane_id));
    let widest = header_widths.values().copied().fold(0.0, f64::max);
    let style = row.dyn_ref::<HtmlElement>()?.style();
    if widest > 0.0 {
        let widest = format!("{}px", widest.ceil());
        style.set_property(SHRUNK_LANE_WIDTH_PROPERTY, &widest).ok()
    } else {
        style
            .remove_property(SHRUNK_LANE_WIDTH_PROPERTY)
            .ok()
            .map(drop)
    }
}

/// Widths by element, never by the column's id: a row that is built again has the same columns in it, and the width
/// of an element that is gone is not theirs.
#[derive(Default)]
struct Widths(RefCell<Vec<(WebElement, f64)>>);

impl Widths {
    fn of(&self, element: &WebElement) -> Option<f64> {
        let widths = self.0.borrow();
        let known = widths.iter().find(|(known, _)| known == element);
        known.map(|(_, width)| *width)
    }

    fn keep(&self, element: WebElement, width: f64) {
        let mut widths = self.0.borrow_mut();
        widths.retain(|(known, _)| *known != element && known.is_connected());
        widths.push((element, width));
    }
}

/// Tells how wide the columns are, those in the middle of a motion too.
struct WidthWatch {
    observer: ResizeObserver,
    _call: Closure<dyn FnMut(js_sys::Array)>,
}

impl WidthWatch {
    fn new(row: &WebElement, widths: Rc<Widths>) -> Option<Self> {
        let call = Closure::<dyn FnMut(js_sys::Array)>::new(move |entries: js_sys::Array| {
            let entries = entries
                .iter()
                .filter_map(|entry: JsValue| entry.dyn_into().ok());
            for entry in entries {
                let entry: ResizeObserverEntry = entry;
                let element = entry.target();
                // One that was taken out of the page has a width of 0, which it never had.
                if !element.is_connected() {
                    continue;
                }
                let size = entry
                    .border_box_size()
                    .get(0)
                    .dyn_into::<ResizeObserverSize>();
                let width =
                    size.map_or_else(|_| entry.content_rect().width(), |size| size.inline_size());
                widths.keep(element, width);
            }
        });
        let observer = ResizeObserver::new(call.as_ref().unchecked_ref()).ok()?;
        for wrapper in wrappers_in(row) {
            observer.observe(&wrapper);
        }
        Some(Self {
            observer,
            _call: call,
        })
    }
}

impl Drop for WidthWatch {
    fn drop(&mut self) {
        self.observer.disconnect();
    }
}

/// What the motion compares.
#[derive(Debug, Clone, PartialEq)]
pub struct LaneWidthChange {
    /// `lane_shapes_key` of the row. The motion runs when it changes.
    pub shapes_key: String,
    /// What a shrunk column's header shows, the names. Another one measures the shared width again.
    pub shrunk_content_key: String,
    /// The project the board shows. Another one is an arrival.
    pub project_id: Option<String>,
    pub dragging: bool,
}

#[derive(Default)]
struct Motion {
    widths: Rc<Widths>,
    watched: RefCell<Option<(WebElement, String, Option<WidthWatch>)>>,
    previous: RefCell<Option<(String, Option<String>)>>,
    /// The names they were measured with, and each column's header.
    header_widths: RefCell<(String, IndexMap<String, f64>)>,
    quiet_until: Cell<f64>,
    animations: RefCell<Vec<Animation>>,
    /// The row the shared width was written on last.
    equalized: RefCell<Option<WebElement>>,
}

impl Motion {
    fn stop(&self) {
        for animation in self.animations.take() {
            animation.cancel();
        }
    }

    fn equalize(&self, row: &WebElement) {
        self.equalized.replace(Some(row.clone()));
        // Fails only for a page that takes no elements.
        let _ = equalize_shrunk_lanes(row, &mut self.header_widths.borrow_mut().1);
    }

    /// Watches the columns again when the row or its columns are others.
    fn watch(&self, row: Option<WebElement>, lane_ids_key: &str) {
        let mut watched = self.watched.borrow_mut();
        let Some(row) = row else {
            *watched = None;
            return;
        };
        let is_watched = watched
            .as_ref()
            .is_some_and(|(element, key, _)| *element == row && key == lane_ids_key);
        if !is_watched {
            *watched = None;
            let watch = WidthWatch::new(&row, Rc::clone(&self.widths));
            *watched = Some((row, lane_ids_key.to_owned(), watch));
        }
    }

    fn change(&self, row: Option<WebElement>, now: &LaneWidthChange) {
        let previous = self
            .previous
            .replace(Some((now.shapes_key.clone(), now.project_id.clone())));
        let previous = previous.filter(|(_, project_id)| *project_id == now.project_id);
        if previous.is_none() {
            self.quiet_until.set(page::now() + ARRIVAL_QUIET_MS);
        }
        let Some(row) = row else {
            return;
        };
        // What still moves ends first. A column in a motion cannot be measured, and a drag measures as it starts.
        self.stop();
        if self.header_widths.borrow().0 != now.shrunk_content_key {
            self.header_widths
                .replace((now.shrunk_content_key.clone(), IndexMap::new()));
        }
        self.equalize(&row);
        let changed_shape = previous.is_some_and(|(shapes_key, _)| shapes_key != now.shapes_key);
        if !changed_shape
            || now.dragging
            || motion_reduced()
            || page::now() < self.quiet_until.get()
        {
            return;
        }
        self.play(&row);
    }

    fn play(&self, row: &WebElement) {
        let moves: Vec<(WebElement, f64, f64)> = wrappers_in(row)
            .into_iter()
            .filter_map(|wrapper| {
                // A column with no width yet is new, and appears at its own.
                let from = self.widths.of(&wrapper).filter(|from| *from > 0.0)?;
                let to = width_of(&wrapper);
                Some((wrapper, from, to))
            })
            .collect();
        if !moves
            .iter()
            .any(|(_, from, to)| (to - from).abs() >= WIDTH_EPSILON_PX)
        {
            return;
        }
        let mut animations = Vec::new();
        let mut run = |element: &WebElement, keyframes: Value| {
            animations.extend(animate(
                element,
                &keyframes,
                LANE_WIDTH_MOTION_MS,
                LANE_WIDTH_MOTION_EASING,
            ));
        };
        for (wrapper, from, to) in moves {
            // The still ones are held too: a column on its share of the row would take the room of the others.
            run(&wrapper, json!([pinned(from), pinned(to)]));
            let lane = wrapper.first_element_child();
            // A column that opens keeps its cards at the final width, so their texts do not break anew.
            if let Some(lane) =
                lane.filter(|lane| to > from && lane.is_instance_of::<HtmlElement>())
            {
                let held = json!({ "minWidth": format!("{to}px") });
                run(&lane, json!([held, held]));
            }
        }
        self.animations.replace(animations);
    }
}

fn pinned(width: f64) -> Value {
    let width = format!("{width}px");
    json!({
        "width": width,
        "minWidth": width,
        "maxWidth": width,
        "flex": "0 0 auto",
        "overflow": "clip",
        "overflowClipMargin": "2px",
    })
}

/// `useLaneWidthMotion`. A resize of the window moves widths with every shape the same, and nothing plays then. Nor
/// does it at first, for a moment after another project opens, during a drag, or with animations off.
///
/// Another `lane_ids_key` watches the columns of the row again.
pub fn use_lane_width_motion(row: &ElementRef, lane_ids_key: String, change: LaneWidthChange) {
    let motion = use_hook(|| Rc::new(Motion::default()));
    use_drop({
        let motion = Rc::clone(&motion);
        move || {
            motion.watch(None, "");
            motion.stop();
        }
    });
    // The page keeps the last element it was told. One that is gone is no row.
    let row_now = {
        let row = row.clone();
        move || row.get().filter(|row| row.is_connected())
    };
    use_effect_on(change, {
        let (motion, row_now) = (Rc::clone(&motion), row_now.clone());
        move |change| motion.change(row_now(), change)
    });
    // After every drawing: no list of what changed can say that the row was built again.
    let drawing = use_hook(|| Rc::new(Cell::new(0_u64)));
    drawing.set(drawing.get().wrapping_add(1));
    use_effect_on(drawing.get(), {
        let (motion, row_now, lane_ids_key) =
            (Rc::clone(&motion), row_now.clone(), lane_ids_key.clone());
        move |_| {
            let row = row_now();
            if let Some(row) = &row
                && motion.equalized.borrow().as_ref() != Some(row)
            {
                motion.equalize(row);
            }
            motion.watch(row, &lane_ids_key);
        }
    });
    // Once more when the fonts are here, which the first measure may have come before.
    use_effect_on(lane_ids_key, move |_| {
        let life = Life::default();
        let ends = life.clone().end_on_drop();
        spawn(async move {
            let fonts = page::document().map(|document| document.fonts());
            // With all fonts here the measure after this drawing was right.
            let ready = fonts
                .filter(|fonts| !are_loaded(fonts))
                .and_then(|fonts| fonts.ready().ok());
            let Some(ready) = ready else {
                return;
            };
            if JsFuture::from(ready).await.is_err() || life.is_over() {
                return;
            }
            if let Some(row) = row_now()
                && motion.animations.borrow().is_empty()
            {
                motion.equalize(&row);
            }
        });
        ends
    });
}
