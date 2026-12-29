//! A 2D canvas that glyphs are drawn on before they go to the atlas.

use js_sys::{Array, Object, Reflect};
use wasm_bindgen::{Clamped, JsCast, JsValue};
use web_sys::{
    CanvasPattern, CanvasRenderingContext2d, Document, DomMatrix, HtmlCanvasElement, ImageData,
    Path2d,
};

use super::Error;
use super::flat::{context, new_canvas};
use crate::draw::color::Color;
use crate::draw::pen::{Font, Pattern, Pen};

#[derive(Clone)]
enum Fill {
    Color(Color),
    Pattern(CanvasPattern),
}

pub struct CanvasPen {
    document: Document,
    canvas: HtmlCanvasElement,
    context: CanvasRenderingContext2d,
    fill: Fill,
    saved: Vec<Fill>,
}

impl CanvasPen {
    pub fn new(document: &Document) -> Result<Self, Error> {
        let canvas = new_canvas(document, 1, 1)?;
        let options = Object::new();
        // Without see-through pixels the browser may smooth letters for the screen's own color stripes.
        Reflect::set(&options, &"alpha".into(), &JsValue::FALSE)?;
        Reflect::set(&options, &"willReadFrequently".into(), &JsValue::TRUE)?;
        Ok(Self {
            document: document.clone(),
            context: canvas
                .get_context_with_context_options("2d", &options)?
                .and_then(|context| context.dyn_into().ok())
                .ok_or(Error::Missing("2D canvas"))?,
            canvas,
            fill: Fill::Color(Color(0xFF)),
            saved: Vec::new(),
        })
    }

    fn pattern(
        &self,
        pattern: Pattern,
        color: Color,
        shift: (f64, f64),
    ) -> Result<CanvasPattern, Error> {
        let height = pattern.cover.len() as u32 / pattern.width;
        let canvas = new_canvas(&self.document, pattern.width, height)?;
        let context = context(&canvas)?;
        let [red, green, blue, alpha] = color.channels();
        let pixels: Vec<u8> = pattern
            .cover
            .iter()
            .flat_map(|cover| [red, green, blue, if *cover == 0 { 0 } else { alpha }])
            .collect();
        let image =
            ImageData::new_with_u8_clamped_array_and_sh(Clamped(&pixels), pattern.width, height)?;
        context.put_image_data(&image, 0.0, 0.0)?;
        let pattern = self
            .context
            .create_pattern_with_html_canvas_element(&canvas, "repeat")?
            .ok_or(Error::Missing("pattern"))?;
        let matrix = DomMatrix::new()?;
        matrix.translate_self(-shift.0, -shift.1);
        let _ = Reflect::get(&pattern, &"setTransform".into())?
            .dyn_into::<js_sys::Function>()
            .map_err(|_| Error::Missing("setTransform"))?
            .call1(&pattern, &matrix)?;
        Ok(pattern)
    }
}

// A canvas call that fails draws nothing, and the glyph is then empty. There is no one to tell.
impl Pen for CanvasPen {
    fn width(&self) -> u32 {
        self.canvas.width()
    }

    fn height(&self) -> u32 {
        self.canvas.height()
    }

    fn grow(&mut self, width: u32, height: u32) {
        self.canvas.set_width(width);
        self.canvas.set_height(height);
    }

    fn save(&mut self) {
        self.context.save();
        self.saved.push(self.fill.clone());
    }

    fn restore(&mut self) {
        self.context.restore();
        if let Some(fill) = self.saved.pop() {
            self.fill = fill;
        }
    }

    fn cover(&mut self, color: Color) {
        // The browser knows both modes, here and below.
        self.context.set_global_composite_operation("copy").ok();
        self.set_fill(color);
        self.fill_rect(0.0, 0.0, f64::from(self.width()), f64::from(self.height()));
        // As above.
        self.context
            .set_global_composite_operation("source-over")
            .ok();
    }

    fn set_fill(&mut self, color: Color) {
        self.context.set_fill_style_str(&color.to_string());
        self.fill = Fill::Color(color);
    }

    fn set_stroke(&mut self, color: Color) {
        self.context.set_stroke_style_str(&color.to_string());
    }

    fn stroke_as_fill(&mut self) {
        match &self.fill {
            Fill::Color(color) => self.context.set_stroke_style_str(&color.to_string()),
            Fill::Pattern(pattern) => self.context.set_stroke_style_canvas_pattern(pattern),
        }
    }

    fn line_width(&self) -> f64 {
        self.context.line_width()
    }

    fn set_line_width(&mut self, width: f64) {
        self.context.set_line_width(width);
    }

    fn set_square_ends(&mut self) {
        self.context.set_line_cap("square");
    }

    fn set_dash(&mut self, lengths: &[f64]) {
        let lengths: Array = lengths.iter().copied().map(JsValue::from).collect();
        // Every list is taken. One that makes no sense changes nothing.
        self.context.set_line_dash(&lengths).ok();
    }

    fn fill_rect(&mut self, x: f64, y: f64, width: f64, height: f64) {
        self.context.fill_rect(x, y, width, height);
    }

    fn fill_pattern(&mut self, pattern: Pattern, color: Color, shift: (f64, f64), area: [f64; 4]) {
        if let Ok(pattern) = self.pattern(pattern, color, shift) {
            self.context.set_fill_style_canvas_pattern(&pattern);
            self.fill = Fill::Pattern(pattern);
            let [x, y, width, height] = area;
            self.fill_rect(x, y, width, height);
        }
    }

    fn clip_rect(&mut self, x: f64, y: f64, width: f64, height: f64) {
        if let Ok(path) = Path2d::new() {
            path.rect(x, y, width, height);
            self.context.clip_with_path_2d(&path);
        }
    }

    fn begin(&mut self) {
        self.context.begin_path();
    }

    fn move_to(&mut self, x: f64, y: f64) {
        self.context.move_to(x, y);
    }

    fn line_to(&mut self, x: f64, y: f64) {
        self.context.line_to(x, y);
    }

    fn quadratic_to(&mut self, control: (f64, f64), to: (f64, f64)) {
        self.context
            .quadratic_curve_to(control.0, control.1, to.0, to.1);
    }

    fn cubic_to(&mut self, first: (f64, f64), second: (f64, f64), to: (f64, f64)) {
        self.context
            .bezier_curve_to(first.0, first.1, second.0, second.1, to.0, to.1);
    }

    fn ellipse(
        &mut self,
        center: (f64, f64),
        radii: (f64, f64),
        angles: (f64, f64),
        is_backwards: bool,
    ) {
        // It is refused only for a radius below zero, and no shape has one.
        self.context
            .ellipse_with_anticlockwise(
                center.0,
                center.1,
                radii.0,
                radii.1,
                0.0,
                angles.0,
                angles.1,
                is_backwards,
            )
            .ok();
    }

    fn close(&mut self) {
        self.context.close_path();
    }

    fn fill(&mut self) {
        self.context.fill();
    }

    fn stroke(&mut self) {
        self.context.stroke();
    }

    fn clip(&mut self) {
        self.context.clip();
    }

    fn set_font(&mut self, font: &Font<'_>, size: f64) {
        let style = if font.is_italic { "italic" } else { "" };
        self.context
            .set_font(&format!("{style} {} {size}px {}", font.weight, font.family));
        self.context.set_text_baseline("ideographic");
    }

    fn fill_text(&mut self, text: &str, x: f64, y: f64) {
        // A place that is no number draws nothing.
        self.context.fill_text(text, x, y).ok();
    }

    fn stroke_text(&mut self, text: &str, x: f64, y: f64) {
        // A place that is no number draws nothing.
        self.context.stroke_text(text, x, y).ok();
    }

    fn has_descent(&mut self, text: &str) -> bool {
        self.context.save();
        self.context.set_text_baseline("alphabetic");
        let measured = self.context.measure_text(text);
        self.context.restore();
        measured.is_ok_and(|measured| measured.actual_bounding_box_descent() > 0.0)
    }

    fn pixels(&mut self, x: u32, y: u32, width: u32, height: u32) -> Vec<u8> {
        self.context
            .get_image_data(
                f64::from(x),
                f64::from(y),
                f64::from(width),
                f64::from(height),
            )
            .map_or_else(
                |_| vec![0; (width * height * 4) as usize],
                |image| image.data().0,
            )
    }
}
