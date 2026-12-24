//! Shows where a dragged window would land. It writes to the element itself, so a drag draws no component again.

use kangentic_ui_common::page::ElementRef;
use wasm_bindgen::JsCast;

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

    pub fn show(&self, rect: PixelRect) {
        self.set("left", &format!("{}px", rect.left));
        self.set("top", &format!("{}px", rect.top));
        self.set("width", &format!("{}px", rect.width));
        self.set("height", &format!("{}px", rect.height));
        self.set("display", "block");
    }

    pub fn hide(&self) {
        self.set("display", "none");
    }

    fn set(&self, property: &str, value: &str) {
        let element = self.0.get();
        if let Some(element) = element.and_then(|element| element.dyn_into::<web_sys::HtmlElement>().ok()) {
            // Fails only for a style that cannot be written, such as a computed one.
            let _ = element.style().set_property(property, value);
        }
    }
}
