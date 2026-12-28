//! Shows where a dragged window would land. It writes to the element itself, so a drag draws no component again.

use kangentic_ui_common::page::ElementRef;
use wasm_bindgen::JsCast;

use super::gesture_page::{LandingPreview, pixels};
use crate::store::geometry::PixelRect;

/// A clone is the same one.
#[derive(Clone, PartialEq)]
pub struct SnapPreviewController(ElementRef);

impl SnapPreviewController {
    #[must_use]
    pub fn new(element: ElementRef) -> Self {
        Self(element)
    }

    /// The preview's element, which `SnapPreview` puts here.
    #[must_use]
    pub fn element(&self) -> &ElementRef {
        &self.0
    }

    fn set(&self, property: &str, value: &str) {
        let element = self.0.get();
        if let Some(element) =
            element.and_then(|element| element.dyn_into::<web_sys::HtmlElement>().ok())
        {
            // Fails only for a style that cannot be written, such as a computed one.
            let _ = element.style().set_property(property, value);
        }
    }
}

impl LandingPreview for SnapPreviewController {
    fn show(&self, rect: PixelRect) {
        self.set("left", &pixels(rect.left));
        self.set("top", &pixels(rect.top));
        self.set("width", &pixels(rect.width));
        self.set("height", &pixels(rect.height));
        self.set("display", "block");
    }

    fn hide(&self) {
        self.set("display", "none");
    }
}
