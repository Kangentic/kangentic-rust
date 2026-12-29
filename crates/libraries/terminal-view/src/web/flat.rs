//! Drawing a scene on a 2D canvas, for when WebGL2 is not there or was taken away. It uses the same glyphs,
//! so it looks the same. xterm 6 has no such renderer. It falls back to elements in the page.

use wasm_bindgen::{Clamped, JsCast};
use web_sys::{CanvasRenderingContext2d, Document, HtmlCanvasElement, ImageData};

use super::Error;
use crate::draw::atlas::Page;
use crate::draw::scene::{Scene, Setting, read_quad, read_rect};

pub(super) fn new_canvas(
    document: &Document,
    width: u32,
    height: u32,
) -> Result<HtmlCanvasElement, Error> {
    let canvas: HtmlCanvasElement = document
        .create_element("canvas")?
        .dyn_into()
        .map_err(|_| Error::Missing("canvas"))?;
    canvas.set_width(width);
    canvas.set_height(height);
    Ok(canvas)
}

pub(super) fn context(canvas: &HtmlCanvasElement) -> Result<CanvasRenderingContext2d, Error> {
    canvas
        .get_context("2d")?
        .and_then(|context| context.dyn_into().ok())
        .ok_or(Error::Missing("2D canvas"))
}

/// The browser's copy of a page of the atlas.
struct Copy {
    canvas: HtmlCanvasElement,
    context: CanvasRenderingContext2d,
    seen: usize,
}

pub struct FlatCanvas {
    document: Document,
    canvas: HtmlCanvasElement,
    context: CanvasRenderingContext2d,
    copies: Vec<Copy>,
    layout: u64,
    bytes: Vec<u8>,
}

impl FlatCanvas {
    pub fn new(document: &Document) -> Result<Self, Error> {
        let canvas = new_canvas(document, 1, 1)?;
        Ok(Self {
            document: document.clone(),
            context: context(&canvas)?,
            canvas,
            copies: Vec::new(),
            layout: 0,
            bytes: Vec::new(),
        })
    }

    #[must_use]
    pub const fn canvas(&self) -> &HtmlCanvasElement {
        &self.canvas
    }

    /// The next draw gets its glyphs from another atlas.
    pub fn forget(&mut self) {
        self.copies.clear();
        self.layout = 0;
    }

    fn follow(&mut self, pages: &[Page], layout: u64) -> Result<(), Error> {
        if self.layout != layout {
            self.copies.clear();
            self.layout = layout;
        }
        for (index, page) in pages.iter().enumerate() {
            if index == self.copies.len() {
                let canvas = new_canvas(&self.document, page.size(), page.size())?;
                self.copies.push(Copy {
                    context: context(&canvas)?,
                    canvas,
                    seen: 0,
                });
            }
            if let Some(copy) = self.copies.get_mut(index)
                && let Some(rows) = page.filled_since(copy.seen)
            {
                let image = ImageData::new_with_u8_clamped_array_and_sh(
                    Clamped(page.pixels(rows)),
                    page.size(),
                    rows.1 - rows.0,
                )?;
                copy.context
                    .put_image_data(&image, 0.0, f64::from(rows.0))?;
                copy.seen = page.changes();
            }
        }
        Ok(())
    }

    fn fill_rects(&self, rects: &[u8]) {
        // The browser reads a color's text each time, so it is set only when it changes.
        let mut last = None;
        for bytes in rects.as_chunks().0 {
            let (place, color) = read_rect(bytes);
            if last.replace(color) != Some(color) {
                self.context.set_fill_style_str(&color.to_string());
            }
            self.context
                .fill_rect(place[0], place[1], place[2], place[3]);
        }
    }

    pub fn draw(
        &mut self,
        scene: &Scene,
        setting: &Setting<'_>,
        pages: &[Page],
        layout: u64,
    ) -> Result<(), Error> {
        self.follow(pages, layout)?;
        self.bytes.clear();
        scene.push_behind(setting, &mut self.bytes);
        self.fill_rects(&self.bytes);
        self.bytes.clear();
        scene.push_glyphs(&mut self.bytes);
        let glyphs = self.bytes.as_chunks().0.iter().filter_map(|bytes| {
            let (glyph, x, y) = read_quad(bytes);
            Some((self.copies.get(usize::from(glyph.page))?, glyph, x, y))
        });
        for (copy, glyph, x, y) in glyphs {
            let [from_x, from_y, width, height] =
                [glyph.x, glyph.y, glyph.width, glyph.height].map(f64::from);
            self.context
                .draw_image_with_html_canvas_element_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(
                    &copy.canvas,
                    from_x,
                    from_y,
                    width,
                    height,
                    f64::from(x),
                    f64::from(y),
                    width,
                    height,
                )?;
        }
        self.fill_rects(scene.above().as_flattened());
        Ok(())
    }
}
