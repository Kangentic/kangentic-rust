//! The arithmetic of the canvas, with no page and no signals: what `@xyflow/system` 1.0.2 and `d3-interpolate`
//! work out for the options the canvas has.

use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};

pub const MIN_ZOOM: f64 = 0.5;
pub const MAX_ZOOM: f64 = 2.0;
/// How far around the pointer a link finds a port.
pub const CONNECTION_RADIUS: f64 = 20.0;
/// Cards this much farther away than [`CONNECTION_RADIUS`] are still looked at, since their ports stick out.
const ADDITIONAL_DISTANCE: f64 = 250.0;
const AUTO_PAN_SPEED: f64 = 15.0;
const AUTO_PAN_DISTANCE: f64 = 40.0;
/// The speed of the wheel when it pans.
const PAN_ON_SCROLL_SPEED: f64 = 0.5;
const BEZIER_CURVATURE: f64 = 0.25;

/// A place on the canvas or on the screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Where the canvas is on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Viewport {
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            zoom: 1.0,
        }
    }
}

impl Viewport {
    /// `pointToRendererPoint`: from the screen to the canvas.
    #[must_use]
    pub fn to_canvas(self, point: Point) -> Point {
        Point {
            x: (point.x - self.x) / self.zoom,
            y: (point.y - self.y) / self.zoom,
        }
    }

    /// `rendererPointToPoint`: from the canvas to the screen.
    #[must_use]
    pub fn to_screen(self, point: Point) -> Point {
        Point {
            x: point.x * self.zoom + self.x,
            y: point.y * self.zoom + self.y,
        }
    }

    /// The viewport with this zoom that shows `on_canvas` at `on_screen`.
    #[must_use]
    pub fn holding(zoom: f64, on_screen: Point, on_canvas: Point) -> Self {
        Self {
            x: on_screen.x - on_canvas.x * zoom,
            y: on_screen.y - on_canvas.y * zoom,
            zoom,
        }
    }

    #[must_use]
    pub fn moved_by(self, movement: Point) -> Self {
        Self {
            x: self.x + movement.x,
            y: self.y + movement.y,
            zoom: self.zoom,
        }
    }

    #[must_use]
    pub fn css_transform(self) -> String {
        let [x, y, zoom] = [self.x, self.y, self.zoom].map(Number::new);
        format!("translate({x}px, {y}px) scale({zoom})")
    }
}

/// The box around all of them. `None` for none.
#[must_use]
pub fn bounds_of(rects: impl IntoIterator<Item = Rect>) -> Option<Rect> {
    let corners = rects
        .into_iter()
        .map(|rect| (rect.x, rect.y, rect.x + rect.width, rect.y + rect.height));
    let around = corners.reduce(|around, corner| {
        (
            around.0.min(corner.0),
            around.1.min(corner.1),
            around.2.max(corner.2),
            around.3.max(corner.3),
        )
    });
    around.map(|(left, top, right, bottom)| Rect {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    })
}

/// `getViewportForBounds` with the same padding on each side, in percent of the canvas.
#[must_use]
pub fn viewport_for_bounds(
    bounds: Rect,
    size: Size,
    min_zoom: f64,
    max_zoom: f64,
    padding_percent: f64,
) -> Viewport {
    let padding = |length: f64| (length * padding_percent * 0.01).floor();
    let (padding_x, padding_y) = (padding(size.width), padding(size.height));
    let x_zoom = (size.width - padding_x * 2.0) / bounds.width;
    let y_zoom = (size.height - padding_y * 2.0) / bounds.height;
    let zoom = x_zoom.min(y_zoom).max(min_zoom).min(max_zoom);
    let centered = Viewport {
        x: size.width / 2.0 - (bounds.x + bounds.width / 2.0) * zoom,
        y: size.height / 2.0 - (bounds.y + bounds.height / 2.0) * zoom,
        zoom,
    };
    let start = centered.to_screen(Point {
        x: bounds.x,
        y: bounds.y,
    });
    let end = centered.to_screen(Point {
        x: bounds.x + bounds.width,
        y: bounds.y + bounds.height,
    });
    let missing = |applied: f64, wanted: f64| (applied.floor() - wanted).min(0.0);
    Viewport {
        x: centered.x - missing(start.x, padding_x) + missing(size.width - end.x, padding_x),
        y: centered.y - missing(start.y, padding_y) + missing(size.height - end.y, padding_y),
        zoom,
    }
}

fn auto_pan_velocity(value: f64, max: f64) -> f64 {
    let min = AUTO_PAN_DISTANCE;
    if value < min {
        (value - min).abs().max(1.0).min(min) / min
    } else if value > max {
        -(value - max).abs().max(1.0).min(min) / min
    } else {
        0.0
    }
}

/// `calcAutoPan`: how far the canvas moves in one frame while something is held near its edge.
#[must_use]
pub fn auto_pan(pointer: Point, size: Size) -> Point {
    Point {
        x: auto_pan_velocity(pointer.x, size.width - AUTO_PAN_DISTANCE) * AUTO_PAN_SPEED,
        y: auto_pan_velocity(pointer.y, size.height - AUTO_PAN_DISTANCE) * AUTO_PAN_SPEED,
    }
}

/// The parts of a wheel event that count.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wheel {
    pub delta_x: f64,
    pub delta_y: f64,
    /// 0 for pixels, 1 for lines, 2 for pages.
    pub delta_mode: u32,
    pub ctrl_key: bool,
    pub shift_key: bool,
}

impl Wheel {
    /// The zoom after this wheel.
    #[must_use]
    pub fn zoomed(&self, zoom: f64, is_mac: bool) -> f64 {
        let factor = if self.ctrl_key && is_mac { 10.0 } else { 1.0 };
        let step = match self.delta_mode {
            0 => 0.002,
            1 => 0.05,
            _ => 1.0,
        };
        let delta = -self.delta_y * step * factor;
        (zoom * 2_f64.powf(delta)).clamp(MIN_ZOOM, MAX_ZOOM)
    }

    /// Where the canvas is after this wheel moved it.
    #[must_use]
    pub fn panned(&self, viewport: Viewport, is_mac: bool) -> Viewport {
        let normalize = if self.delta_mode == 1 { 20.0 } else { 1.0 };
        let (delta_x, delta_y) = if !is_mac && self.shift_key {
            (self.delta_y * normalize, 0.0)
        } else {
            (self.delta_x * normalize, self.delta_y * normalize)
        };
        // Divided and multiplied again, as the original does, so that the last digits are the same.
        let shift = |delta: f64| -(delta / viewport.zoom) * PAN_ON_SCROLL_SPEED;
        Viewport {
            x: viewport.x + viewport.zoom * shift(delta_x),
            y: viewport.y + viewport.zoom * shift(delta_y),
            zoom: viewport.zoom,
        }
    }

    /// What it does to a canvas under `pointer`: it zooms with Ctrl or the key for it, and else moves it. A pinch on a
    /// touchpad says Ctrl with no key. `None` when the key is held and the zoom is at its end.
    #[must_use]
    pub fn turned(
        &self,
        viewport: Viewport,
        pointer: Point,
        is_zoom_key_held: bool,
        is_mac: bool,
    ) -> Option<Viewport> {
        if !self.ctrl_key && !is_zoom_key_held {
            return Some(self.panned(viewport, is_mac));
        }
        let zoom = self.zoomed(viewport.zoom, is_mac);
        #[expect(clippy::float_cmp, reason = "the library compares them like this")]
        let is_same = zoom == viewport.zoom;
        (!is_zoom_key_held || !is_same)
            .then(|| Viewport::holding(zoom, pointer, viewport.to_canvas(pointer)))
    }
}

/// The ease of a moving canvas: slow, fast, slow.
#[must_use]
pub fn ease_in_out(time: f64) -> f64 {
    // Multiplied one by one, as the original does: `powi` rounds the last digit another way.
    let cubed = |value: f64| value * value * value;
    let doubled = time * 2.0;
    if doubled <= 1.0 {
        cubed(doubled) / 2.0
    } else {
        (cubed(doubled - 2.0) + 2.0) / 2.0
    }
}

/// d3's `interpolateZoom`: a way from one view to another that zooms out in between when it is far. A view is its
/// middle and its width.
#[derive(Debug, Clone, Copy)]
struct ViewPath {
    from: [f64; 3],
    delta_x: f64,
    delta_y: f64,
    /// Without it the middle stays where it is.
    bend: Option<Bend>,
    length: f64,
}

#[derive(Debug, Clone, Copy)]
struct Bend {
    distance: f64,
    start: f64,
}

const RHO: f64 = std::f64::consts::SQRT_2;
const RHO_2: f64 = 2.0;
const RHO_4: f64 = 4.0;

fn cosh(x: f64) -> f64 {
    let power = x.exp();
    (power + 1.0 / power) / 2.0
}

fn sinh(x: f64) -> f64 {
    let power = x.exp();
    (power - 1.0 / power) / 2.0
}

fn tanh(x: f64) -> f64 {
    let power = (2.0 * x).exp();
    (power - 1.0) / (power + 1.0)
}

impl ViewPath {
    fn new(from: [f64; 3], to: [f64; 3]) -> Self {
        let [from_x, from_y, from_width] = from;
        let [to_x, to_y, to_width] = to;
        let (delta_x, delta_y) = (to_x - from_x, to_y - from_y);
        let squared = delta_x * delta_x + delta_y * delta_y;
        if squared < 1e-12 {
            return Self {
                from,
                delta_x,
                delta_y,
                bend: None,
                length: (to_width / from_width).ln() / RHO,
            };
        }
        let distance = squared.sqrt();
        let widths = to_width * to_width - from_width * from_width;
        let start = (widths + RHO_4 * squared) / (2.0 * from_width * RHO_2 * distance);
        let end = (widths - RHO_4 * squared) / (2.0 * to_width * RHO_2 * distance);
        let bend_of = |value: f64| ((value * value + 1.0).sqrt() - value).ln();
        let (start, end) = (bend_of(start), bend_of(end));
        Self {
            from,
            delta_x,
            delta_y,
            bend: Some(Bend { distance, start }),
            length: (end - start) / RHO,
        }
    }

    fn at(&self, time: f64) -> [f64; 3] {
        let [from_x, from_y, from_width] = self.from;
        let Some(Bend { distance, start }) = self.bend else {
            return [
                from_x + time * self.delta_x,
                from_y + time * self.delta_y,
                from_width * (RHO * time * self.length).exp(),
            ];
        };
        let gone = time * self.length;
        let cosh_start = cosh(start);
        let part =
            from_width / (RHO_2 * distance) * (cosh_start * tanh(RHO * gone + start) - sinh(start));
        [
            from_x + part * self.delta_x,
            from_y + part * self.delta_y,
            from_width * cosh_start / cosh(RHO * gone + start),
        ]
    }
}

/// The canvas on its way from one place to another.
#[derive(Debug, Clone, Copy)]
pub struct Glide {
    path: ViewPath,
    to: Viewport,
    middle: Point,
    width: f64,
}

impl Glide {
    #[must_use]
    pub fn new(from: Viewport, to: Viewport, size: Size) -> Self {
        let middle = Point {
            x: size.width / 2.0,
            y: size.height / 2.0,
        };
        let width = size.width.max(size.height);
        let view = |viewport: Viewport| {
            let center = viewport.to_canvas(middle);
            [center.x, center.y, width / viewport.zoom]
        };
        Self {
            path: ViewPath::new(view(from), view(to)),
            to,
            middle,
            width,
        }
    }

    /// Where it is at an eased time between 0 and 1.
    #[must_use]
    pub fn at(&self, eased: f64) -> Viewport {
        if eased >= 1.0 {
            return self.to;
        }
        let [x, y, width] = self.path.at(eased);
        Viewport::holding(self.width / width, self.middle, Point { x, y })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Left,
    Right,
}

impl Side {
    #[must_use]
    pub const fn opposite(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HandleType {
    Source,
    Target,
}

impl HandleType {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Source => "source",
            Self::Target => "target",
        }
    }
}

/// Where a port is in its card, as it measures.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct HandleBounds {
    pub id: Option<String>,
    #[serde(rename = "type")]
    pub handle_type: HandleType,
    pub position: Side,
    #[serde(flatten)]
    pub rect: Rect,
}

impl HandleBounds {
    /// Where a line meets the port of a card that is at `card`.
    #[must_use]
    pub fn line_end(&self, card: Point) -> Point {
        let x = card.x + self.rect.x;
        Point {
            x: match self.position {
                Side::Left => x,
                Side::Right => x + self.rect.width,
            },
            y: card.y + self.rect.y + self.rect.height / 2.0,
        }
    }

    #[must_use]
    pub fn center(&self, card: Point) -> Point {
        Point {
            x: card.x + self.rect.x + self.rect.width / 2.0,
            y: card.y + self.rect.y + self.rect.height / 2.0,
        }
    }
}

/// A card, as a link that looks for a port sees it.
#[derive(Debug, Clone, Copy)]
pub struct CardPorts<'a> {
    pub key: &'a str,
    pub rect: Rect,
    /// Those a link starts at first.
    pub handles: &'a [HandleBounds],
}

/// `getOverlappingArea`.
#[must_use]
pub fn overlapping_area(first: Rect, second: Rect) -> f64 {
    let overlap = |start: f64, length: f64, other_start: f64, other_length: f64| {
        ((start + length).min(other_start + other_length) - start.max(other_start)).max(0.0)
    };
    (overlap(first.x, first.width, second.x, second.width)
        * overlap(first.y, first.height, second.y, second.height))
    .ceil()
}

/// `getClosestHandle` for a link that starts at the port `from` of a card, which is where a link always starts here.
#[must_use]
pub fn closest_handle<'a>(
    pointer: Point,
    cards: impl IntoIterator<Item = CardPorts<'a>>,
    from: (&str, Option<&str>),
) -> Option<(&'a str, &'a HandleBounds)> {
    let reach = CONNECTION_RADIUS + ADDITIONAL_DISTANCE;
    let around = Rect {
        x: pointer.x - reach,
        y: pointer.y - reach,
        width: reach * 2.0,
        height: reach * 2.0,
    };
    let mut closest: Option<(&str, &HandleBounds)> = None;
    let mut shortest = f64::INFINITY;
    let near = cards
        .into_iter()
        .filter(|card| overlapping_area(around, card.rect) > 0.0);
    for card in near {
        let place = Point {
            x: card.rect.x,
            y: card.rect.y,
        };
        for handle in card.handles {
            if handle.handle_type == HandleType::Source && (card.key, handle.id.as_deref()) == from
            {
                continue;
            }
            let center = handle.center(place);
            let distance = ((center.x - pointer.x).powi(2) + (center.y - pointer.y).powi(2)).sqrt();
            if distance > CONNECTION_RADIUS {
                continue;
            }
            // Of several just as close, the first that a link can end at.
            let is_better_tie = distance <= shortest
                && handle.handle_type == HandleType::Target
                && closest.is_some_and(|(_, other)| other.handle_type == HandleType::Source);
            if distance < shortest || is_better_tie {
                closest = Some((card.key, handle));
                shortest = distance;
            }
        }
    }
    closest
}

/// `getBezierPath` between two ports at the sides of cards.
#[must_use]
pub fn bezier_path(source: Point, source_side: Side, target: Point, target_side: Side) -> String {
    let offset = |distance: f64| {
        if distance >= 0.0 {
            0.5 * distance
        } else {
            BEZIER_CURVATURE * 25.0 * (-distance).sqrt()
        }
    };
    let control = |side: Side, from: Point, to: Point| match side {
        Side::Left => from.x - offset(from.x - to.x),
        Side::Right => from.x + offset(to.x - from.x),
    };
    let numbers = [
        source.x,
        source.y,
        control(source_side, source, target),
        control(target_side, target, source),
        target.x,
        target.y,
    ];
    let [source_x, source_y, first, second, target_x, target_y] = numbers.map(Number::new);
    format!("M{source_x},{source_y} C{first},{source_y} {second},{target_y} {target_x},{target_y}")
}

/// Whether a card shows at all in the canvas.
#[must_use]
pub fn is_in_view(card: Rect, viewport: Viewport, size: Size) -> bool {
    let start = viewport.to_canvas(Point { x: 0.0, y: 0.0 });
    let view = Rect {
        x: start.x,
        y: start.y,
        width: size.width / viewport.zoom,
        height: size.height / viewport.zoom,
    };
    overlapping_area(view, card) > 0.0
}
