//! Drawing one glyph on its own background, and cutting it out again.
//!
//! The browser smooths a letter's edges against the color behind it, so a glyph is drawn once for each
//! background it is on. Then everything that still has the background's color is made transparent.
//!
//! Follows `_drawToCache` in `TextureAtlas.ts` of xterm.js's WebGL addon.
//! Copyright (c) 2017 The xterm.js authors. MIT License.

use super::cells::{Paint, is_powerline};
use super::color::{Color, Colors};
use super::custom;
use super::pen::{Font, Pen};
use super::size::CellSize;
use crate::model::line::{bg_flag, color, fg_flag};
use kangentic_shared_domain::js::round;

/// Room around a glyph for the parts that leave its cell.
const PADDING: u32 = 4;
const DIM: f64 = 0.5;

/// How glyphs look. Two terminals that share all of this share their glyphs.
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub family: String,
    /// In CSS pixels.
    pub size: f64,
    pub weight: String,
    pub bold_weight: String,
    pub cell: CellSize,
    pub colors: Colors,
}

impl Style {
    /// How thick an underline is, in screen pixels.
    #[must_use]
    pub fn line_width(&self) -> u32 {
        ((self.size * self.cell.ratio / 15.0).floor() as u32).max(1)
    }
}

/// A glyph's pixels without the empty ones around it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Drawn {
    pub width: u32,
    pub height: u32,
    /// How far the glyph's corner is up and left of its cell's.
    pub left: i32,
    pub top: i32,
    pub pixels: Vec<u8>,
}

/// The low 26 bits: a color and what kind it is.
#[derive(Clone, Copy)]
struct Named(u32);

impl Named {
    const fn is_default(self) -> bool {
        self.0 & color::MODE_MASK == 0
    }

    const fn is_rgb(self) -> bool {
        self.0 & color::MODE_MASK == color::RGB
    }

    /// The color, or none for the default. Bold text takes the bright one of the first eight.
    fn color(self, colors: &Colors, is_bold: bool) -> Option<Color> {
        if self.is_default() {
            None
        } else if self.is_rgb() {
            Some(Color::from_packed(self.0 & color::RGB_MASK))
        } else {
            let index = (self.0 & 0xFF) as usize;
            let index = if is_bold && index < 8 {
                index + 8
            } else {
                index
            };
            Some(colors.palette[index])
        }
    }
}

/// Makes what has the background's color transparent. Returns whether nothing is left.
fn clear(pixels: &mut [u8], background: Color, foreground: Color, clears_near: bool) -> bool {
    let [red, green, blue, _] = background.channels();
    let [fg_red, fg_green, fg_blue, _] = foreground.channels();
    let far = |a: u8, b: u8| u32::from(a.abs_diff(b));
    // Pixels this near to the background are cleared too, or they show where glyphs overlap.
    let near = (far(red, fg_red) + far(green, fg_green) + far(blue, fg_blue)) / 12;
    let mut is_empty = true;
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let distance = far(pixel[0], red) + far(pixel[1], green) + far(pixel[2], blue);
        if distance == 0 || (clears_near && distance < near) {
            // The color goes too, as it does when xterm puts the pixels into a canvas.
            *pixel = [0; 4];
        } else {
            is_empty = false;
        }
    }
    is_empty
}

struct Drawing<'a, P> {
    pen: &'a mut P,
    style: &'a Style,
    paint: Paint,
    padding: f64,
    background: Color,
    foreground: Color,
    line_width: f64,
    /// Half a pixel for an odd line width, so the line covers whole pixels.
    half: f64,
    cells: u32,
}

/// Draws `text`, which takes `cells` cells. Returns none when there is nothing to see.
pub(super) fn draw<P: Pen>(
    pen: &mut P,
    style: &Style,
    text: &str,
    cells: u32,
    paint: Paint,
    largest: u32,
) -> Option<Drawn> {
    if paint.fg & fg_flag::INVISIBLE != 0 {
        return None;
    }
    let cell = &style.cell;
    let units = text.encode_utf16().count();
    let allowed_width = (cell.cell_width * (units as u32).max(2) + PADDING).min(largest);
    let allowed_height = (cell.cell_height + PADDING * 2).min(largest);
    // As in xterm there is room for four cells, and what a glyph draws past its own width still counts.
    let width = allowed_width.max(cell.cell_width * 4 + PADDING);
    if pen.width() < width || pen.height() < allowed_height {
        pen.grow(pen.width().max(width), pen.height().max(allowed_height));
    }

    let is_bold = paint.fg & fg_flag::BOLD != 0;
    let is_inverse = paint.fg & fg_flag::INVERSE != 0;
    let colors = &style.colors;
    let (front, behind) = if is_inverse {
        (Named(paint.bg), Named(paint.fg))
    } else {
        (Named(paint.fg), Named(paint.bg))
    };
    let (own_front, own_behind) = if is_inverse {
        (colors.background, colors.foreground)
    } else {
        (colors.foreground, colors.background)
    };
    let background = behind.color(colors, false).unwrap_or(own_behind).opaque();
    let mut foreground = front.color(colors, is_bold).unwrap_or(own_front);
    if paint.bg & bg_flag::DIM != 0 {
        foreground = foreground.faded(DIM);
    }

    let only = {
        let mut units = text.encode_utf16();
        units
            .next()
            .filter(|_| units.next().is_none())
            .map(u32::from)
    };
    // These fill their cell to its edge, so nothing is left around them.
    let is_tight = only.is_some_and(|code| matches!(code, 0xE0B0..=0xE0B7));
    let padding = if is_tight { 0 } else { PADDING };

    pen.save();
    pen.cover(background);
    let font = Font {
        is_italic: paint.bg & bg_flag::ITALIC != 0,
        weight: if is_bold {
            &style.bold_weight
        } else {
            &style.weight
        },
        family: &style.family,
    };
    pen.set_font(&font, style.size * cell.ratio);
    pen.set_fill(foreground);

    let line_width = f64::from(style.line_width());
    let mut drawing = Drawing {
        pen,
        style,
        paint,
        padding: f64::from(padding),
        background,
        foreground,
        line_width,
        half: if style.line_width() % 2 == 1 {
            0.5
        } else {
            0.0
        },
        cells,
    };
    let is_custom = custom::draw(
        drawing.pen,
        text,
        style,
        (drawing.padding, drawing.padding),
        foreground,
        background,
        paint.ext >> 29,
    );
    let mut clears_near = !only.is_some_and(is_powerline);
    if drawing.has_underline() {
        clears_near &= !drawing.underline(text, is_custom);
    }
    if paint.bg & bg_flag::OVERLINE != 0 {
        drawing.overline();
    }
    if !is_custom {
        drawing.letters(text, clears_near);
    }
    if paint.fg & fg_flag::STRIKETHROUGH != 0 {
        drawing.strike();
    }
    pen.restore();

    let (width, height) = (pen.width(), pen.height());
    let mut pixels = pen.pixels(0, 0, width, height);
    if clear(&mut pixels, background, foreground, clears_near) {
        return None;
    }
    let area = if is_tight {
        (cell.cell_width, cell.cell_height)
    } else {
        (allowed_width, height)
    };
    let mut drawn = cut(&pixels, width, area, padding);
    drawn.left += padding as i32;
    drawn.top += padding as i32;
    if is_tight || is_custom {
        // These take the whole cell, not only the room of a letter in it.
        drawn.left += (cell.cell_width.cast_signed() - cell.char_width.cast_signed()).div_euclid(2);
        drawn.top += cell.char_top;
    }
    Some(drawn)
}

/// Finds the smallest box around what is drawn and copies it out.
fn cut(pixels: &[u8], stride: u32, (width, height): (u32, u32), padding: u32) -> Drawn {
    let is_drawn = |x: u32, y: u32| {
        x < stride
            && pixels
                .get(((y * stride + x) * 4 + 3) as usize)
                .is_some_and(|alpha| *alpha != 0)
    };
    let row = |y: u32| (0..width).any(|x| is_drawn(x, y));
    let column = |x: u32| (0..height).any(|y| is_drawn(x, y));
    let top = (0..height).find(|y| row(*y)).unwrap_or(0);
    let left = (0..padding + width).find(|x| column(*x)).unwrap_or(0);
    let right = (padding..padding + width)
        .rev()
        .find(|x| column(*x))
        .unwrap_or(width);
    let bottom = (0..height).rev().find(|y| row(*y)).unwrap_or(height);

    let mut drawn = Drawn {
        width: (right + 1).saturating_sub(left),
        height: bottom + 1 - top,
        left: -left.cast_signed(),
        top: -top.cast_signed(),
        pixels: Vec::new(),
    };
    drawn.pixels = vec![0; (drawn.width * drawn.height * 4) as usize];
    let inside = drawn.width.min(stride.saturating_sub(left));
    for (index, target) in drawn
        .pixels
        .chunks_exact_mut((drawn.width * 4) as usize)
        .enumerate()
    {
        let start = (((top + index as u32) * stride + left) * 4) as usize;
        let length = (inside * 4) as usize;
        if let Some(source) = pixels.get(start..start + length) {
            target[..length].copy_from_slice(source);
        }
    }
    drawn
}

impl<P: Pen> Drawing<'_, P> {
    const fn has_underline(&self) -> bool {
        self.paint.fg & fg_flag::UNDERLINE != 0
            || (self.paint.bg & bg_flag::HAS_EXTENDED != 0 && self.underline_style() != 0)
    }

    const fn underline_style(&self) -> u32 {
        (self.paint.ext >> 26) & 7
    }

    fn char_height(&self) -> f64 {
        f64::from(self.style.cell.char_height)
    }

    fn cell_width(&self) -> f64 {
        f64::from(self.style.cell.cell_width)
    }

    /// Returns whether the line has a color of its own.
    fn underline(&mut self, text: &str, is_custom: bool) -> bool {
        self.pen.save();
        self.pen.set_line_width(self.line_width);
        let named = if self.paint.bg & bg_flag::HAS_EXTENDED != 0 {
            Named(self.paint.ext)
        } else {
            Named(self.paint.fg)
        };
        let is_bold = self.paint.fg & fg_flag::BOLD != 0;
        let own = named.color(&self.style.colors, is_bold);
        if let Some(own) = own {
            self.pen.set_stroke(own);
            self.pen.set_fill(own);
        } else {
            self.pen.stroke_as_fill();
        }

        self.pen.begin();
        let upper = (self.padding + self.char_height()).ceil() - self.half;
        let lower = upper + self.line_width * 2.0;
        let (mut top, mut bottom) = (upper, lower);
        let mut shift = f64::from(self.paint.ext >> 29);
        for index in 0..self.cells {
            self.pen.save();
            let left = self.padding + f64::from(index) * self.cell_width();
            let right = left + self.cell_width();
            (top, bottom) = (upper, lower);
            match self.underline_style() {
                2 => {
                    self.line(left, right, upper);
                    self.line(left, right, lower);
                }
                3 => {
                    top = self.char_height() + 1.0;
                    bottom = top + 3.0 * self.style.cell.ratio;
                    self.waves(left, top, bottom);
                }
                4 => shift = self.dots(left, right, upper, shift),
                5 => {
                    let width = right - left;
                    let line = (0.6 * width).floor();
                    let gap = (0.3 * width).floor();
                    self.pen.set_dash(&[line, gap, width - line - gap]);
                    self.line(left, right, upper);
                }
                _ => self.line(left, right, upper),
            }
            if self.underline_style() != 3 {
                self.pen.stroke();
            }
            self.pen.restore();
        }
        self.pen.restore();

        // Letters that reach below the line get an edge in the background's color, so the two do not
        // touch. In a small font that looks odd.
        if !is_custom && self.style.size >= 12.0 && text != " " && self.pen.has_descent(text) {
            self.pen.save();
            let above = (self.line_width / 2.0).ceil();
            self.pen.clip_rect(
                self.padding,
                top - above,
                self.cell_width() * f64::from(self.cells),
                bottom - top + above,
            );
            self.pen.set_line_width(self.style.cell.ratio * 3.0);
            self.pen.set_stroke(self.background);
            self.pen
                .stroke_text(text, self.padding, self.padding + self.char_height());
            self.pen.restore();
        }
        own.is_some()
    }

    fn line(&mut self, left: f64, right: f64, y: f64) {
        self.pen.move_to(left, y);
        self.pen.line_to(right, y);
    }

    /// A zigzag, from the drawing the Monaco editor uses. It is 6 wide and 3 high.
    fn waves(&mut self, left: f64, top: f64, bottom: f64) {
        const SHAPES: [[(f64, f64); 4]; 3] = [
            [(0.0, 2.0), (1.0, 3.0), (2.4, 3.0), (0.0, 0.6)],
            [(5.5, 0.0), (2.5, 3.0), (1.1, 3.0), (4.1, 0.0)],
            [(4.0, 0.0), (6.0, 2.0), (6.0, 0.6), (5.4, 0.0)],
        ];
        self.pen
            .clip_rect(left, top, self.cell_width(), bottom - top);
        let across = self.cell_width() / 6.0;
        let down = (bottom - top) / 3.0;
        for shape in SHAPES {
            self.pen.begin();
            for (index, (x, y)) in shape.into_iter().enumerate() {
                let (x, y) = (left + x * across, bottom - y * down);
                if index == 0 {
                    self.pen.move_to(x, y);
                } else {
                    self.pen.line_to(x, y);
                }
            }
            self.pen.close();
            self.pen.fill();
        }
    }

    /// `shift` is how far into a dot and its gap the cell starts. Returns where the next one starts.
    fn dots(&mut self, left: f64, right: f64, y: f64, shift: f64) -> f64 {
        let dot = self.line_width;
        let is_in_gap = shift >= dot;
        let first = if shift == 0.0 {
            0.0
        } else if is_in_gap {
            dot * 2.0 - shift
        } else {
            dot - shift
        };
        self.pen.set_dash(&[dot, dot]);
        if is_in_gap || first == 0.0 {
            self.line(left + first, right, y);
        } else {
            self.line(left, left + first, y);
            self.line(left + first + dot, right, y);
        }
        (right - left - (round(dot) * 2.0 - shift)) % (round(dot) * 2.0)
    }

    fn overline(&mut self) {
        self.pen.set_line_width(self.line_width);
        self.pen.stroke_as_fill();
        self.pen.begin();
        let width = f64::from(self.style.cell.char_width * self.cells);
        self.line(self.padding, self.padding + width, self.padding + self.half);
        self.pen.stroke();
    }

    fn letters(&mut self, text: &str, clears_near: bool) {
        let base = self.padding + self.char_height();
        self.pen.fill_text(text, self.padding, base);
        if text != "_" {
            return;
        }
        // Some fonts put the underscore below the cell. It moves up until it shows, by 5 pixels at most.
        let corner = self.padding as u32;
        let cell = self.style.cell;
        for up in 0..=5 {
            if up > 0 {
                self.pen.save();
                self.pen.set_fill(self.background);
                let (width, height) = (f64::from(self.pen.width()), f64::from(self.pen.height()));
                self.pen.fill_rect(0.0, 0.0, width, height);
                self.pen.restore();
                self.pen.fill_text(text, self.padding, base - f64::from(up));
            }
            let mut pixels = self
                .pen
                .pixels(corner, corner, cell.cell_width, cell.cell_height);
            if !clear(&mut pixels, self.background, self.foreground, clears_near) {
                break;
            }
        }
    }

    fn strike(&mut self) {
        let size = self.style.size * self.style.cell.ratio;
        let width = (size / 10.0).floor().max(1.0);
        // As in xterm, whether to move by half a pixel depends on the width of the line before this one.
        let half = if self.pen.line_width() % 2.0 == 1.0 {
            0.5
        } else {
            0.0
        };
        self.pen.set_line_width(width);
        self.pen.stroke_as_fill();
        self.pen.begin();
        let y = self.padding + (self.char_height() / 2.0).floor() - half;
        let length = f64::from(self.style.cell.char_width * self.cells);
        self.line(self.padding, self.padding + length, y);
        self.pen.stroke();
    }
}
