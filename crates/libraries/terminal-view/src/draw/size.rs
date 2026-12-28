//! How large a cell is.
//!
//! Follows `_updateDimensions` in `WebglRenderer.ts` of xterm.js's WebGL addon.
//! Copyright (c) 2018 The xterm.js authors. MIT License.

use kangentic_shared_domain::js::round;

/// Sizes in the pixels of the screen. A cell is a whole number of them, so glyphs stay sharp.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CellSize {
    pub char_width: u32,
    pub char_height: u32,
    pub char_left: i32,
    pub char_top: i32,
    pub cell_width: u32,
    pub cell_height: u32,
    /// Screen pixels to one CSS pixel.
    pub ratio: f64,
}

impl CellSize {
    /// `width` and `height` are the CSS pixels one character of the font takes.
    #[must_use]
    pub fn new(width: f64, height: f64, ratio: f64, line_height: f64, letter_spacing: f64) -> Self {
        let char_width = (width * ratio).floor();
        let char_height = (height * ratio).ceil();
        let cell_height = (char_height * line_height).floor();
        let is_single = (line_height - 1.0).abs() < f64::EPSILON;
        Self {
            char_width: char_width as u32,
            char_height: char_height as u32,
            char_left: (letter_spacing / 2.0).floor() as i32,
            char_top: if is_single {
                0
            } else {
                round((cell_height - char_height) / 2.0) as i32
            },
            cell_width: (char_width + round(letter_spacing)) as u32,
            cell_height: cell_height as u32,
            ratio,
        }
    }

    /// Whether the font has been measured, and a cell can be drawn.
    #[must_use]
    pub const fn is_known(&self) -> bool {
        self.cell_width > 0 && self.cell_height > 0
    }

    /// The CSS pixels a grid of cells takes on the page.
    #[must_use]
    pub fn on_page(&self, columns: usize, rows: usize) -> (f64, f64) {
        let whole = |cells: usize, size: u32| round(cells as f64 * f64::from(size) / self.ratio);
        (
            whole(columns, self.cell_width),
            whole(rows, self.cell_height),
        )
    }

    /// A cell in CSS pixels.
    #[must_use]
    pub fn cell_on_page(&self) -> (f64, f64) {
        (
            f64::from(self.cell_width) / self.ratio,
            f64::from(self.cell_height) / self.ratio,
        )
    }
}
