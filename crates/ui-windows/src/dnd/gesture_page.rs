//! The page under a drag. A drag moves what it drags by writing to the elements, so it draws no component again
//! until it ends.

use std::collections::HashMap;
use std::rc::Rc;

use kangentic_ui_common::page::{self, ElementRef};
use kangentic_ui_helpers_text::terminal_layout_transition::{TerminalLayouts, terminal_layout_scope_of};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Event, HtmlElement, PointerEvent};

use crate::store::geometry::PixelRect;
use crate::terminal::browser::PageElement;
use crate::tiling::resolve_layout::{TileLayout, TileSeam};

/// What a press, a move or a release says of the pointer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pointer {
    pub id: i32,
    /// The button that changed: 0 for the primary one.
    pub button: i16,
    pub x: f64,
    pub y: f64,
}

impl Pointer {
    #[must_use]
    pub fn of(event: &Event) -> Option<Self> {
        let event = event.dyn_ref::<PointerEvent>()?;
        // A pointer can be between two pixels, which `web_sys` leaves out.
        let place = |name: &str| {
            let place = js_sys::Reflect::get(event, &JsValue::from(name)).ok();
            place.and_then(|place| place.as_f64()).unwrap_or_default()
        };
        Some(Self {
            id: event.pointer_id(),
            button: event.button(),
            x: place("clientX"),
            y: place("clientY"),
        })
    }
}

/// A length as the original writes it to a style.
pub(crate) fn pixels(length: f64) -> String {
    // Makes -0 a 0, which JavaScript writes with no sign.
    format!("{}px", length + 0.0)
}

/// A length as React writes the number of a `style` prop.
pub(crate) fn length(length: f64) -> String {
    if length == 0.0 {
        "0".to_owned()
    } else {
        pixels(length)
    }
}

pub(crate) fn translate(x: f64, y: f64) -> String {
    format!("translate3d({}, {}, 0)", pixels(x), pixels(y))
}

/// An element that a drag moves, or measures.
pub trait PaneElement {
    /// Where it is in the window (`getBoundingClientRect`).
    fn rect(&self) -> PixelRect;
    /// An empty value takes the property away.
    fn set_style(&self, name: &str, value: &str);
    /// Every event of the pointer comes here from now on, wherever it is. Nothing happens for a pointer that is
    /// gone.
    fn hold_pointer(&self, pointer_id: i32);
    /// Lets the pointer go when this element holds it.
    fn release_pointer(&self, pointer_id: i32);
    /// `runTerminalLayoutChange` in the scope that this element is in: runs `change` before it returns, and has the
    /// terminals there keep their picture until they have a new one.
    fn change_layout(&self, change: Box<dyn FnOnce()>);
}

pub type Pane = Rc<dyn PaneElement>;

pub(crate) fn place(pane: &dyn PaneElement, rect: PixelRect) {
    pane.set_style("left", &pixels(rect.left));
    pane.set_style("top", &pixels(rect.top));
    pane.set_style("width", &pixels(rect.width));
    pane.set_style("height", &pixels(rect.height));
}

/// The page around the panes.
pub trait GesturePage {
    fn by_test_id(&self, test_id: &str) -> Option<Pane>;
    /// Whether a drag over text selects it.
    fn set_text_selectable(&self, is_selectable: bool);
}

/// Where a dragged window would land, shown.
pub trait LandingPreview {
    fn show(&self, rect: PixelRect);
    fn hide(&self);
}

/// The real page.
#[derive(Clone)]
pub struct BrowserGestures {
    pub layouts: Rc<TerminalLayouts<PageElement>>,
}

impl BrowserGestures {
    /// The element a component keeps, for a drag.
    #[must_use]
    pub fn pane(&self, element: &ElementRef) -> Option<Pane> {
        self.pane_of(element.get()?)
    }

    fn pane_of(&self, element: web_sys::Element) -> Option<Pane> {
        Some(Rc::new(BrowserPane {
            element: element.dyn_into().ok()?,
            layouts: Rc::clone(&self.layouts),
        }))
    }
}

impl GesturePage for BrowserGestures {
    fn by_test_id(&self, test_id: &str) -> Option<Pane> {
        let selector = format!("[data-testid=\"{test_id}\"]");
        let found = page::document()?.query_selector(&selector).ok()?;
        self.pane_of(found?)
    }

    fn set_text_selectable(&self, is_selectable: bool) {
        if let Some(body) = page::document().and_then(|document| document.body()) {
            let value = if is_selectable { "" } else { "none" };
            // A name and values that every page knows.
            let _ = body.style().set_property("user-select", value);
        }
    }
}

struct BrowserPane {
    element: HtmlElement,
    layouts: Rc<TerminalLayouts<PageElement>>,
}

impl PaneElement for BrowserPane {
    fn rect(&self) -> PixelRect {
        let rect = self.element.get_bounding_client_rect();
        PixelRect {
            left: rect.left(),
            top: rect.top(),
            width: rect.width(),
            height: rect.height(),
        }
    }

    fn set_style(&self, name: &str, value: &str) {
        // Fails only for a style that cannot be written, such as a computed one.
        let _ = self.element.style().set_property(name, value);
    }

    fn hold_pointer(&self, pointer_id: i32) {
        // Fails for a pointer that is gone.
        let _ = self.element.set_pointer_capture(pointer_id);
    }

    fn release_pointer(&self, pointer_id: i32) {
        if self.element.has_pointer_capture(pointer_id) {
            // Fails for a pointer that is gone.
            let _ = self.element.release_pointer_capture(pointer_id);
        }
    }

    fn change_layout(&self, change: Box<dyn FnOnce()>) {
        let element = PageElement(self.element.clone().into());
        let scope = terminal_layout_scope_of(Some(&element));
        self.layouts.run_layout_change(scope.as_ref(), change);
    }
}

/// The windows and the seams of a tile layout, for a drag that moves all of them.
#[derive(Default)]
pub(crate) struct LayoutPanes {
    frames: HashMap<String, Pane>,
    seams: HashMap<String, Pane>,
}

impl LayoutPanes {
    /// Those on the page now.
    pub(crate) fn find(page: &dyn GesturePage, layout: &TileLayout) -> Self {
        let frame = |id: &String| Some((id.clone(), page.by_test_id(&format!("window-frame-{id}"))?));
        let seam = |seam: &TileSeam| {
            let key = seam.key();
            let pane = page.by_test_id(&format!("tile-splitter-{key}"))?;
            Some((key, pane))
        };
        Self {
            frames: layout.rects.keys().filter_map(frame).collect(),
            seams: layout.seams.iter().filter_map(seam).collect(),
        }
    }

    pub(crate) fn place(&self, layout: &TileLayout) {
        for (id, rect) in &layout.rects {
            if let Some(pane) = self.frames.get(id) {
                place(&**pane, *rect);
            }
        }
        for seam in &layout.seams {
            if let Some(pane) = self.seams.get(&seam.key()) {
                place(&**pane, seam.rect);
            }
        }
    }
}

/// [`PaneElement::change_layout`] for an element that may be gone. The change is made either way.
pub(crate) fn change_layout(near: Option<&Pane>, change: impl FnOnce() + 'static) {
    match near {
        Some(pane) => pane.change_layout(Box::new(change)),
        None => change(),
    }
}
