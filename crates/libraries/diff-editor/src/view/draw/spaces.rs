//! The dots for spaces and the arrows for tabs, as a drawing on top of a row. A port of `whitespace.js` for
//! `renderWhitespace: 'boundary'`.

use kangentic_shared_domain::js::{round, to_fixed};

use crate::view::text::characters::{SPACE, TAB, first_not_blank, last_not_blank};
use crate::view::text::wrap::{ShownLine, as_float};

/// What the signs are drawn with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpaceDrawing<'input> {
    pub row_height: usize,
    /// How wide a space is, in pixels.
    pub space_width: f64,
    pub longest: Option<usize>,
    pub color: &'input str,
}

/// Whether the blank at an offset gets a sign. `end` is where the drawn part of the row ends.
fn is_shown(line: &ShownLine, end: usize, offset: usize) -> bool {
    let text = &line.text;
    let unit = text[offset];
    let before = offset.checked_sub(1).map(|offset| text[offset]);
    let after = text[..end].get(offset + 1).copied();
    let is_single = |before: Option<u16>| before != Some(SPACE) && after != Some(SPACE);
    let is_inside = first_not_blank(text).is_some_and(|first| offset >= first)
        && last_not_blank(text).is_some_and(|last| offset <= last);
    if is_inside && unit == SPACE && is_single(before) {
        return false;
    }
    // The space a wrapped row ends in.
    let ends_row = line.goes_on && offset + 1 == end;
    !(ends_row && unit == SPACE && !matches!(before, Some(SPACE | TAB)))
}

fn circle(drawing: &SpaceDrawing<'_>, left: f64) -> String {
    let rounded = |value: f64| to_fixed(value, 2);
    let cut = |value: f64| rounded(value).parse::<f64>().unwrap_or(value);
    let radius = cut(drawing.space_width / 7.0);
    let center = cut(left + drawing.space_width / 2.0);
    let start = rounded(center - radius);
    let middle = rounded(as_float(drawing.row_height) / 2.0);
    let across = rounded(radius * 2.0);
    format!(
        "M {start} {middle} a {radius} {radius} 0 1 0 {across} 0 a {radius} {radius} 0 1 0 -{across} 0 Z "
    )
}

fn arrow(drawing: &SpaceDrawing<'_>, left: f64) -> String {
    let (width, middle) = (drawing.space_width, as_float(drawing.row_height) / 2.0);
    let half_stroke = width / 7.0 / 2.0;
    let tip = 100.0 / 125.0 * width;
    let (x3, y3) = (tip - 0.2 * tip, half_stroke + 0.2 * tip);
    let (x4, y4) = (x3 + 0.1 * tip, y3 + 0.1 * tip);
    let (x5, y5) = (x4 + 0.35 * tip, y4 - 0.35 * tip);
    let points = [
        (0.0, half_stroke),
        (tip, half_stroke),
        (x3, y3),
        (x4, y4),
        (x5, y5),
        (x5, -y5),
        (x4, -y4),
        (x3, -y3),
        (tip, -half_stroke),
        (0.0, -half_stroke),
    ];
    let points =
        points.map(|(x, y)| format!("{} {}", to_fixed(left + x, 2), to_fixed(middle + y, 2)));
    format!("M {} Z ", points.join(" L "))
}

/// The drawing for one row. `left` says how far from the left the character at an offset is, or `None` when it is not
/// drawn. A row with nothing to show gets an empty drawing.
#[must_use]
pub fn draw_spaces(
    line: &ShownLine,
    drawing: &SpaceDrawing<'_>,
    left: impl Fn(usize) -> Option<f64>,
) -> String {
    let length = line.text.len();
    let end = drawing
        .longest
        .map_or(length, |longest| longest.min(length));
    let mut path = String::new();
    let mut furthest = 0.0_f64;
    for offset in line.first_column - 1..end {
        let unit = line.text[offset];
        if !matches!(unit, TAB | SPACE) || !is_shown(line, end, offset) {
            continue;
        }
        let Some(left) = left(offset) else {
            continue;
        };
        furthest = furthest.max(left);
        path.push_str(&if unit == TAB {
            arrow(drawing, left)
        } else {
            circle(drawing, left)
        });
    }
    let width = round(furthest + drawing.space_width);
    let (height, color) = (drawing.row_height, drawing.color);
    let path = if path.is_empty() {
        path
    } else {
        format!("<path d=\"{path}\" />")
    };
    format!(
        "<svg style=\"bottom:0;position:absolute;width:{width}px;height:{height}px\" viewBox=\"0 0 {width} {height}\" \
         xmlns=\"http://www.w3.org/2000/svg\" fill=\"{color}\">{path}</svg>"
    )
}
