//! How wide a text is on this page.

use std::cell::OnceCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_common::page;
use kangentic_ui_utils_text::look::text_measure::TextMeasurer;
use wasm_bindgen::JsCast;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};

/// What measures the texts of a screen. A clone is the same one.
#[derive(Clone)]
pub struct PageText(pub Rc<dyn TextMeasurer>);

impl PartialEq for PageText {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Default for PageText {
    /// Asks the browser.
    fn default() -> Self {
        Self(Rc::new(Canvas::default()))
    }
}

/// The one a context provides, or one that asks the browser. Call it once for a screen, because each has a canvas.
pub fn use_page_text() -> PageText {
    use_hook(|| try_consume_context().unwrap_or_default())
}

/// A canvas nobody sees.
#[derive(Default)]
struct Canvas(OnceCell<Option<CanvasRenderingContext2d>>);

fn new_context() -> Option<CanvasRenderingContext2d> {
    let canvas = page::document()?.create_element("canvas").ok()?;
    let canvas = canvas.dyn_into::<HtmlCanvasElement>().ok()?;
    canvas.get_context("2d").ok()??.dyn_into().ok()
}

impl TextMeasurer for Canvas {
    fn body_font_family(&self) -> Option<String> {
        let window = page::window()?;
        let body = window.document()?.body()?;
        let style = window.get_computed_style(&body).ok()??;
        style.get_property_value("font-family").ok()
    }

    fn text_width(&self, text: &str, font: &str) -> Option<f64> {
        let context = self.0.get_or_init(new_context).as_ref()?;
        context.set_font(font);
        context.measure_text(text).ok().map(|size| size.width())
    }
}
