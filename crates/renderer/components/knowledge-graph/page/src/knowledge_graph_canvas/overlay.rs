//! The names on the map as elements of the page. A frame moves them itself, with no drawing of the component.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use dioxus::prelude::*;
use kangentic_graph_view::math::Vector3;
use kangentic_shared_types::Number;
use kangentic_ui_common::page::{ElementRef, mounted};
use web_sys::HtmlElement;
use web_sys::wasm_bindgen::JsCast;

use super::labels::{Names, Placed, Placement};
use super::styles::{Labelled, RegionKey, region_key};
use crate::knowledge_graph_canvas::knowledge_graph_scene::KnowledgeGraphScene;

struct Chip {
    element: HtmlElement,
    text: String,
}

/// The names' elements, and what the last frame did with them.
#[derive(Default)]
pub(super) struct Overlay {
    pub labelled: RefCell<Labelled>,
    pub island_anchors: RefCell<Vec<Vector3>>,
    pub placement: RefCell<Placement>,
    regions: RefCell<HashMap<RegionKey, HtmlElement>>,
    islands: RefCell<HashMap<String, HtmlElement>>,
    chips: RefCell<Vec<Option<Chip>>>,
    pub press: Cell<Option<Press>>,
    pub did_drag: Cell<bool>,
}

/// Where the button went down, and what was there then. The camera goes on moving until it is up again, and the node
/// could be somewhere else.
#[derive(Clone, Copy)]
pub(super) struct Press {
    pub x: f64,
    pub y: f64,
    pub hit: Option<usize>,
}

fn html(event: &MountedEvent) -> Option<HtmlElement> {
    mounted(event)?.dyn_into().ok()
}

/// How a name lies on its place.
#[derive(Clone, Copy)]
enum Anchor {
    Middle,
    BottomEdge,
}

/// Moves an element, or hides it where it is.
fn put(element: &HtmlElement, at: Option<Placed>, anchor: Anchor) {
    let style = element.style();
    // Fails only for a property that no style can have.
    let set = |name, value: &str| {
        let _ = style.set_property(name, value);
    };
    let Some(Placed { x, y, opacity }) = at else {
        return set("opacity", "0");
    };
    let shift = match anchor {
        Anchor::Middle => "translate(-50%, -50%)",
        Anchor::BottomEdge => "translate(-50%, -100%)",
    };
    set(
        "transform",
        &format!("translate3d({x}px, {y}px, 0) {shift}"),
    );
    set("opacity", &opacity.to_string());
}

impl Overlay {
    pub fn keep_region(&self, id: Number, event: &MountedEvent) {
        if let Some(element) = html(event) {
            self.regions.borrow_mut().insert(region_key(id), element);
        }
    }

    pub fn keep_island(&self, key: String, event: &MountedEvent) {
        if let Some(element) = html(event) {
            self.islands.borrow_mut().insert(key, element);
        }
    }

    pub fn keep_chip(&self, slot: usize, event: &MountedEvent) {
        let mut chips = self.chips.borrow_mut();
        if chips.len() <= slot {
            chips.resize_with(slot + 1, || None);
        }
        chips[slot] = html(event).map(|element| Chip {
            element,
            text: String::new(),
        });
    }

    /// Places every name for this frame. `island_keys` are the keys of [`keep_island`](Self::keep_island), in the
    /// order of the islands.
    pub fn draw(
        &self,
        scene: &KnowledgeGraphScene,
        container: &ElementRef,
        names: &Names<'_>,
        island_keys: &[String],
    ) {
        let Some(container) = container.get() else {
            self.placement.take();
            return;
        };
        let (width, height) = (container.client_width(), container.client_height());
        let placement = names.place(&scene.camera, f64::from(width), f64::from(height));

        let islands = self.islands.borrow();
        for (key, at) in island_keys.iter().zip(&placement.islands) {
            if let Some(element) = islands.get(key) {
                put(element, *at, Anchor::BottomEdge);
            }
        }
        let regions = self.regions.borrow();
        for (region, at) in names.regions.iter().zip(&placement.regions) {
            if let Some(element) = regions.get(&region_key(region.id)) {
                put(element, *at, Anchor::Middle);
            }
        }
        for (slot, chip) in self.chips.borrow_mut().iter_mut().enumerate() {
            let Some(chip) = chip else {
                continue;
            };
            let title = placement.titles.get(slot);
            // A new text makes the browser lay the page out again.
            if let Some(title) = title.filter(|title| title.text != chip.text) {
                chip.element.set_text_content(Some(&title.text));
                chip.text.clone_from(&title.text);
            }
            put(&chip.element, title.map(|title| title.at), Anchor::Middle);
        }
        self.placement.replace(placement);
    }
}
