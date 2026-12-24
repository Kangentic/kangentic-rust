//! Lines, boxes and blocks, drawn to fit the cell instead of taken from the font.

use super::color::Color;
use super::glyph::Style;
use super::pen::Pen;

pub(super) fn draw<P: Pen>(
    _pen: &mut P,
    _text: &str,
    _style: &Style,
    _at: (f64, f64),
    _foreground: Color,
    _background: Color,
    _variant: u32,
) -> bool {
    false
}
