//! What drawing a glyph needs from the browser. The page's pen is a 2D canvas, a test's a list of calls.

use super::color::Color;

/// How a cell's font looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Font<'a> {
    pub is_italic: bool,
    pub weight: &'a str,
    pub family: &'a str,
}

/// A small image that repeats, one byte a pixel: how much of the pen's color it takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pattern {
    pub width: u32,
    pub cover: &'static [u8],
}

/// A canvas to draw one glyph on. Colors, widths and the clip last until the `restore` after them.
pub trait Pen {
    fn width(&self) -> u32;
    fn height(&self) -> u32;
    /// Makes the canvas wider or higher, which empties it.
    fn grow(&mut self, width: u32, height: u32);

    fn save(&mut self);
    fn restore(&mut self);
    /// Fills the whole canvas, also where something was drawn.
    fn cover(&mut self, color: Color);

    fn set_fill(&mut self, color: Color);
    fn set_stroke(&mut self, color: Color);
    /// Draws lines with what fills areas now, a pattern included.
    fn stroke_as_fill(&mut self);
    fn line_width(&self) -> f64;
    fn set_line_width(&mut self, width: f64);
    /// Ends lines half their width past their last point.
    fn set_square_ends(&mut self);
    fn set_dash(&mut self, lengths: &[f64]);

    fn fill_rect(&mut self, x: f64, y: f64, width: f64, height: f64);
    /// Fills with a pattern in `color`, which starts at the canvas's corner less `shift`.
    fn fill_pattern(&mut self, pattern: Pattern, color: Color, shift: (f64, f64), area: [f64; 4]);
    fn clip_rect(&mut self, x: f64, y: f64, width: f64, height: f64);

    fn begin(&mut self);
    fn move_to(&mut self, x: f64, y: f64);
    fn line_to(&mut self, x: f64, y: f64);
    fn quadratic_to(&mut self, control: (f64, f64), to: (f64, f64));
    fn cubic_to(&mut self, first: (f64, f64), second: (f64, f64), to: (f64, f64));
    fn ellipse(
        &mut self,
        center: (f64, f64),
        radii: (f64, f64),
        angles: (f64, f64),
        is_backwards: bool,
    );
    fn close(&mut self);
    fn fill(&mut self);
    fn stroke(&mut self);
    /// Keeps what is drawn from here on inside the path.
    fn clip(&mut self);

    fn set_font(&mut self, font: &Font<'_>, size: f64);
    fn fill_text(&mut self, text: &str, x: f64, y: f64);
    fn stroke_text(&mut self, text: &str, x: f64, y: f64);
    /// Whether any of the text goes below the line that letters stand on.
    fn has_descent(&mut self, text: &str) -> bool;

    /// The pixels of an area as red, green, blue and alpha.
    fn pixels(&mut self, x: u32, y: u32, width: u32, height: u32) -> Vec<u8>;
}
