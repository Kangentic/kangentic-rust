//! A canvas with marks for all of the text.

use wasm_bindgen::JsCast;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};

use crate::page::dom::node::Node;
use crate::page::{Error, window};
use crate::view::draw::ruler::Mark;
use crate::view::scroll::{float, whole};

pub(in crate::page) struct Canvas {
    pub node: Node,
    context: CanvasRenderingContext2d,
    /// In the pixels of the canvas.
    pub width: f64,
    pub height: f64,
    pub ratio: f64,
}

pub(in crate::page) fn pixel_ratio() -> f64 {
    window().map_or(1.0, |window| window.device_pixel_ratio())
}

impl Canvas {
    pub(in crate::page) fn new(class: &str, contain: &str) -> Result<Self, Error> {
        let mut node = Node::new("canvas", class)?;
        node.styles(&[
            ("position", "absolute"),
            ("transform", "translate3d(0px, 0px, 0px)"),
            ("contain", contain),
        ]);
        let context = node
            .element
            .unchecked_ref::<HtmlCanvasElement>()
            .get_context("2d")?
            .and_then(|context| context.dyn_into().ok())
            .ok_or(Error::Missing("canvas"))?;
        Ok(Self {
            node,
            context,
            width: 0.0,
            height: 0.0,
            ratio: 1.0,
        })
    }

    /// Sets how large it is on the page. A canvas of another size is empty.
    pub(in crate::page) fn size(&mut self, width: i64, height: f64) {
        let ratio = pixel_ratio();
        self.node.pixels("width", width);
        self.node.pixels("height", height);
        let (width, height) = (float(width) * ratio, height * ratio);
        let is_same = (self.width, self.height, self.ratio) == (width, height, ratio);
        if !is_same {
            (self.width, self.height, self.ratio) = (width, height, ratio);
            let canvas: &HtmlCanvasElement = self.node.element.unchecked_ref();
            let pixels = |size: f64| u32::try_from(whole(size)).unwrap_or(0);
            canvas.set_width(pixels(width));
            canvas.set_height(pixels(height));
        }
    }

    pub(in crate::page) fn clear(&self) {
        self.context.clear_rect(0.0, 0.0, self.width, self.height);
    }

    pub(in crate::page) fn fill(&self, color: &str, marks: &[Mark], left: f64, width: f64) {
        self.context.set_fill_style_str(color);
        for mark in marks {
            let height = float(mark.to - mark.from);
            self.context
                .fill_rect(left, float(mark.from), width, height);
        }
    }

    /// The lines at the left and at the top.
    pub(in crate::page) fn draw_border(&self, color: &str) {
        self.context.begin_path();
        self.context.set_line_width(1.0);
        self.context.set_stroke_style_str(color);
        self.context.move_to(0.0, 0.0);
        self.context.line_to(0.0, self.height);
        self.context.move_to(1.0, 0.0);
        self.context.line_to(self.width, 0.0);
        self.context.stroke();
    }
}
