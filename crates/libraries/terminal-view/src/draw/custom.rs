//! Lines, boxes and blocks, drawn to fit the cell instead of taken from the font.
//!
//! `custom.txt` holds one glyph a line: its code point, then its parts with ` | ` between them. A part is a
//! kind with its options, then the drawing in parts of a cell, as SVG writes a path. `0.5-1y` is the middle
//! less 15% of a cell's width. The table was generated from xterm's `CustomGlyphDefinitions.ts`, and the
//! test compares every glyph with what the original draws.
//!
//! Follows `CustomGlyphRasterizer.ts` of xterm.js's WebGL addon.
//! Copyright (c) 2021 The xterm.js authors. MIT License.

use std::f64::consts::PI;
use std::sync::LazyLock;

use super::color::Color;
use super::glyph::Style;
use super::pen::{Pattern, Pen};
use kangentic_shared_domain::js::round;

/// Sorted by code point.
static GLYPHS: LazyLock<Vec<(u32, &str)>> = LazyLock::new(|| {
    include_str!("custom.txt")
        .lines()
        .filter_map(|line| {
            let (code, parts) = line.split_once(' ')?;
            Some((u32::from_str_radix(code, 16).ok()?, parts))
        })
        .collect()
});

/// Where each dot of a braille letter is, in eighths of the cell, from its lowest bit up.
const BRAILLE_DOTS: [(f64, f64); 8] = [
    (1.0, 0.0),
    (1.0, 2.0),
    (1.0, 4.0),
    (5.0, 0.0),
    (5.0, 2.0),
    (5.0, 4.0),
    (1.0, 6.0),
    (5.0, 6.0),
];

#[derive(Clone, Copy)]
struct Area {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// How a kind of part reads its numbers.
#[derive(Clone, Copy)]
enum Fit {
    Exact,
    /// Onto half pixels, so a line of one pixel is sharp.
    Pixels,
    /// With room on the left and right.
    Padded(f64, f64),
}

struct Part<'a> {
    kind: &'a str,
    options: &'a str,
    drawing: &'a str,
}

impl<'a> Part<'a> {
    fn new(text: &'a str) -> Self {
        let (head, drawing) = text.split_once(' ').unwrap_or((text, ""));
        let (kind, options) = head.split_once(':').unwrap_or((head, ""));
        Self {
            kind,
            options,
            drawing,
        }
    }

    fn has(&self, option: &str) -> bool {
        self.options.split(':').any(|one| one == option)
    }

    fn number(&self, name: char) -> Option<f64> {
        self.options
            .split(':')
            .find_map(|one| one.strip_prefix(name)?.parse().ok())
    }
}

/// Draws `text` when it is one of these characters. Returns whether it was.
pub(super) fn draw<P: Pen>(
    pen: &mut P,
    text: &str,
    style: &Style,
    at: (f64, f64),
    foreground: Color,
    background: Color,
    variant: u32,
) -> bool {
    let mut letters = text.chars();
    let (Some(letter), None) = (letters.next(), letters.next()) else {
        return false;
    };
    let code = u32::from(letter);
    let cell = &style.cell;
    let (cell_width, cell_height) = (f64::from(cell.cell_width), f64::from(cell.cell_height));
    let (char_width, char_height) = (f64::from(cell.char_width), f64::from(cell.char_height));
    let whole = Area {
        x: at.0,
        y: at.1,
        width: cell_width,
        height: cell_height,
    };
    if let 0x2800..=0x28FF = code {
        braille(pen, code & 0xFF, whole);
        return true;
    }
    let Ok(index) = GLYPHS.binary_search_by_key(&code, |(code, _)| *code) else {
        return false;
    };
    for part in GLYPHS[index].1.split(" | ") {
        let (part, inside) = match part.split_once(" in ") {
            Some((part, inside)) => (part, Some(inside)),
            None => (part, None),
        };
        let part = Part::new(part);
        let area = if part.has("char") {
            Area {
                x: at.0 + (cell_width - char_width) / 2.0,
                y: at.1 + (cell_height - char_height) / 2.0,
                width: char_width,
                height: char_height,
            }
        } else {
            whole
        };
        if let Some(inside) = inside {
            pen.save();
            pen.begin();
            Path::new(area, Fit::Exact).draw(pen, inside);
            pen.clip();
        }
        draw_part(pen, &part, style, area, foreground, background, variant);
        if inside.is_some() {
            pen.restore();
        }
    }
    true
}

fn draw_part<P: Pen>(
    pen: &mut P,
    part: &Part<'_>,
    style: &Style,
    area: Area,
    foreground: Color,
    background: Color,
    variant: u32,
) {
    let ratio = style.cell.ratio;
    let stroke = part.number('w');
    let end = |pen: &mut P| {
        if let Some(width) = stroke {
            pen.stroke_as_fill();
            pen.set_line_width(ratio * width);
            pen.stroke();
        } else {
            pen.fill();
        }
    };
    match part.kind {
        "solid" => {
            let (across, down) = (area.width / 8.0, area.height / 8.0);
            for block in part.drawing.split(' ') {
                let mut numbers = block.split(',').map(|number| number.parse().unwrap_or(0.0));
                let mut next = || numbers.next().unwrap_or(0.0);
                let (x, y, width, height) = (next(), next(), next(), next());
                pen.fill_rect(
                    area.x + x * across,
                    area.y + y * down,
                    width * across,
                    height * down,
                );
            }
        }
        "dots" => {
            let cover: &[u8] = if part.has("light") {
                &[1, 0, 0, 0]
            } else if part.has("medium") {
                &[1, 0, 0, 1]
            } else if part.has("dark") {
                &[1, 1, 1, 0]
            } else {
                &[0, 1, 1, 0]
            };
            // Moved by a pixel in cells of an odd size, so the dots go on from cell to cell.
            let shift = (f64::from((variant >> 1) & 1), f64::from(variant & 1));
            let place = [area.x, area.y, area.width, area.height];
            pen.fill_pattern(Pattern { width: 2, cover }, foreground, shift, place);
        }
        "line" => {
            pen.save();
            pen.clip_rect(area.x, area.y, area.width, area.height);
            pen.begin();
            Path::new(area, Fit::Pixels).draw(pen, part.drawing);
            end(pen);
            pen.close();
            pen.restore();
        }
        "path" => {
            pen.begin();
            Path::new(area, Fit::Exact).draw(pen, part.drawing);
            end(pen);
        }
        "cut" => {
            pen.save();
            pen.fill_rect(area.x, area.y, area.width, area.height);
            pen.set_fill(background);
            pen.set_stroke(background);
            pen.set_line_width(ratio);
            pen.set_square_ends();
            pen.begin();
            Path::new(area, Fit::Exact).draw(pen, part.drawing);
            if part.has("stroke") {
                pen.stroke();
            } else {
                pen.fill();
            }
            pen.restore();
        }
        _ => {
            pen.clip_rect(area.x, area.y, area.width, area.height);
            pen.begin();
            let width = style.size / 12.0;
            pen.set_line_width(ratio * width);
            let room = |name| part.number(name).unwrap_or(0.0) * (width / 2.0) * ratio;
            Path::new(area, Fit::Padded(room('l'), room('r'))).draw(pen, part.drawing);
            if part.has("stroke") {
                pen.stroke_as_fill();
                pen.stroke();
            } else {
                pen.fill();
            }
            pen.close();
        }
    }
}

fn braille<P: Pen>(pen: &mut P, dots: u32, area: Area) {
    let across = area.width / 8.0;
    let above = area.height * 0.1;
    let down = area.height * 0.8 / 8.0;
    let radius = across.min(down);
    for (bit, (x, y)) in BRAILLE_DOTS.into_iter().enumerate() {
        if dots & (1 << bit) != 0 {
            let center = (
                area.x + (x + 1.0) * across,
                area.y + above + (y + 1.0) * down,
            );
            pen.begin();
            pen.ellipse(center, (radius, radius), (0.0, PI * 2.0), false);
            pen.fill();
        }
    }
}

/// Draws the steps of a path.
struct Path {
    area: Area,
    fit: Fit,
    now: (f64, f64),
    /// The last curve's control point, which a `T` mirrors.
    control: (f64, f64),
    was_curve: bool,
}

impl Path {
    const fn new(area: Area, fit: Fit) -> Self {
        Self {
            area,
            fit,
            now: (0.0, 0.0),
            control: (0.0, 0.0),
            was_curve: false,
        }
    }

    /// Reads a number such as `0.5-1y`.
    fn number(&self, text: &str) -> f64 {
        let is_part = |byte: u8| matches!(byte, b'+' | b'-');
        let mut value = 0.0;
        let mut rest = text;
        while !rest.is_empty() {
            let end = rest.bytes().skip(1).position(is_part);
            let (term, after) = rest.split_at(end.map_or(rest.len(), |end| end + 1));
            rest = after;
            let across = 0.15;
            if let Some(count) = term.strip_suffix('x') {
                value += count.parse().unwrap_or(0.0) * across;
            } else if let Some(count) = term.strip_suffix('y') {
                value +=
                    count.parse().unwrap_or(0.0) * (across / self.area.height * self.area.width);
            } else {
                value += term.parse().unwrap_or(0.0);
            }
        }
        value
    }

    fn x(&self, part: f64) -> f64 {
        let (left, right) = match self.fit {
            Fit::Padded(left, right) => (left, right),
            _ => (0.0, 0.0),
        };
        self.fitted(part * (self.area.width - left - right)) + (self.area.x + left)
    }

    fn y(&self, part: f64) -> f64 {
        self.fitted(part * self.area.height) + self.area.y
    }

    fn fitted(&self, value: f64) -> f64 {
        if matches!(self.fit, Fit::Pixels) && value != 0.0 {
            round(value + 0.5) - 0.5
        } else {
            value
        }
    }

    fn draw<P: Pen>(&mut self, pen: &mut P, steps: &str) {
        for step in steps.split(' ') {
            let Some((name, numbers)) = step.split_at_checked(1) else {
                continue;
            };
            if name == "Z" {
                pen.close();
                self.was_curve = false;
                continue;
            }
            let numbers: Vec<f64> = numbers.split(',').map(|text| self.number(text)).collect();
            self.step(pen, name, &numbers);
        }
    }

    fn step<P: Pen>(&mut self, pen: &mut P, name: &str, numbers: &[f64]) {
        let point = |index: usize| (self.x(numbers[index]), self.y(numbers[index + 1]));
        match (name, numbers.len()) {
            ("M", 2) => {
                self.now = point(0);
                self.control = self.now;
                pen.move_to(self.now.0, self.now.1);
            }
            ("L", 2) => {
                self.now = point(0);
                self.control = self.now;
                pen.line_to(self.now.0, self.now.1);
            }
            ("H" | "V", 1) => {
                self.now = if name == "H" {
                    (self.x(numbers[0]), self.now.1)
                } else {
                    (self.now.0, self.y(numbers[0]))
                };
                self.control = self.now;
                pen.line_to(self.now.0, self.now.1);
            }
            ("Q", 4) => {
                (self.control, self.now) = (point(0), point(2));
                pen.quadratic_to(self.control, self.now);
            }
            ("T", 2) => {
                let to = point(0);
                self.control = if self.was_curve {
                    (
                        2.0 * self.now.0 - self.control.0,
                        2.0 * self.now.1 - self.control.1,
                    )
                } else {
                    self.now
                };
                self.now = to;
                pen.quadratic_to(self.control, self.now);
            }
            ("C", 6) => {
                let first = point(0);
                (self.control, self.now) = (point(2), point(4));
                pen.cubic_to(first, self.control, self.now);
            }
            ("A", 7) => {
                let radii = (numbers[0] * self.area.width, numbers[1] * self.area.height);
                let to = point(5);
                arc(
                    pen,
                    self.now,
                    radii,
                    (numbers[3] != 0.0, numbers[4] != 0.0),
                    to,
                );
                self.now = to;
                // As in xterm, a `T` after it goes by the step before it.
                return;
            }
            _ => {}
        }
        self.was_curve = matches!(name, "Q" | "T");
    }
}

/// An arc as SVG gives it, from one end to the other. None in the table is turned.
fn arc<P: Pen>(
    pen: &mut P,
    from: (f64, f64),
    (mut across, mut down): (f64, f64),
    (is_large, is_clockwise): (bool, bool),
    to: (f64, f64),
) {
    if across == 0.0 || down == 0.0 {
        pen.line_to(to.0, to.1);
        return;
    }
    let (x, y) = ((from.0 - to.0) / 2.0, (from.1 - to.1) / 2.0);
    let too_far = x * x / (across * across) + y * y / (down * down);
    if too_far > 1.0 {
        across *= too_far.sqrt();
        down *= too_far.sqrt();
    }
    let (across_2, down_2) = (across * across, down * down);
    let rest = (across_2 * down_2 - across_2 * (y * y) - down_2 * (x * x))
        / (across_2 * (y * y) + down_2 * (x * x));
    let side = if is_large == is_clockwise { -1.0 } else { 1.0 };
    let scale = side * rest.max(0.0).sqrt();
    let (middle_x, middle_y) = (scale * (across * y / down), scale * -(down * x / across));
    let center = (
        middle_x + f64::midpoint(from.0, to.0),
        middle_y + f64::midpoint(from.1, to.1),
    );
    let start = ((y - middle_y) / down).atan2((x - middle_x) / across);
    let mut turn = ((-y - middle_y) / down).atan2((-x - middle_x) / across) - start;
    if !is_clockwise && turn > 0.0 {
        turn -= 2.0 * PI;
    } else if is_clockwise && turn < 0.0 {
        turn += 2.0 * PI;
    }
    pen.ellipse(center, (across, down), (start, start + turn), !is_clockwise);
}
