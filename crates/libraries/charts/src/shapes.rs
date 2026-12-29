//! The outlines a chart draws: a bar, a part of a ring, and a smooth line with the area under it.
//!
//! After Recharts 3.11 (MIT, Copyright (c) 2015-present recharts): `Rectangle.js`, `Sector.js`. The smooth
//! line is `curveMonotoneX` of d3-shape (ISC, Copyright 2010-2022 Mike Bostock). The spaces and line ends in the
//! outlines are the original's.

use std::f64::consts::PI;
use std::fmt::Write as _;

use super::number::{text3, text4};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// A rectangle, from its top left.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Area {
    #[must_use]
    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    #[must_use]
    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    /// The same with no height below 0. `layout` never gives a plot a width below 0.
    #[must_use]
    pub fn at_least_nothing(self) -> Self {
        Self {
            height: self.height.max(0.0),
            ..self
        }
    }

    /// Whether anything can be drawn in it.
    #[must_use]
    pub fn has_room(&self) -> bool {
        self.width > 0.0 && self.height > 0.0
    }

    /// Whether all of it is a number. The browser draws nothing for one that is not, and says nothing.
    #[must_use]
    pub fn is_finite(&self) -> bool {
        let all = [self.x, self.y, self.width, self.height];
        all.iter().all(|part| part.is_finite())
    }

    /// Whether the point is in it or on its edge.
    #[must_use]
    pub fn contains(&self, point: Point) -> bool {
        point.x >= self.x
            && point.x <= self.right()
            && point.y >= self.y
            && point.y <= self.bottom()
    }
}

/// A bar with square corners.
#[must_use]
pub fn square_bar(bar: Area) -> String {
    format!(
        "M {},{} h {} v {} h {} Z",
        text4(bar.x),
        text4(bar.y),
        text4(bar.width),
        text4(bar.height),
        text4(-bar.width)
    )
}

/// A bar whose two upper corners are round, less so when the bar is small.
#[must_use]
fn round_bar(bar: Area, radius: f64) -> String {
    let Area {
        x,
        y,
        width,
        height,
    } = bar;
    let largest = (super::number::round4(width) / 2.0).min(super::number::round4(height) / 2.0);
    if largest <= 0.0 {
        return square_bar(bar);
    }
    let radius = radius.min(largest);
    let corner = text4(radius);
    let (left, right) = (text4(x), text4(bar.right()));
    let (top, bottom, side) = (text4(y), text4(bar.bottom()), text4(y + radius));
    format!(
        "M{left},{side}A {corner},{corner},0,0,1,{},{top}L {},{top}A {corner},{corner},0,0,1,\n        {right},{side}L {right},{bottom}L {left},{bottom}Z",
        text4(x + radius),
        text4(x + width - radius),
    )
}

/// The outline of one bar, or of its part of a stack. One with no width or no height is not drawn at all.
#[must_use]
pub fn bar_outline(bar: Area, is_stacked: bool) -> Option<String> {
    let has_room = bar.width != 0.0 && bar.height != 0.0;
    has_room.then(|| {
        if is_stacked {
            square_bar(bar)
        } else {
            round_bar(bar, 4.0)
        }
    })
}

/// The point at an angle in degrees. 0 is to the right, and it goes round against the clock.
#[must_use]
pub fn on_circle(center: Point, radius: f64, angle: f64) -> Point {
    const RADIAN: f64 = PI / 180.0;
    Point {
        x: center.x + (-RADIAN * angle).cos() * radius,
        y: center.y + (-RADIAN * angle).sin() * radius,
    }
}

/// A part of a ring. `start` and `end` differ, and `end` is never the smaller one.
#[must_use]
pub fn sector(center: Point, inner: f64, outer: f64, start: f64, end: f64) -> String {
    // A whole circle would end where it starts, and draw nothing.
    let angle = (end - start).min(359.999);
    let end = start + angle;
    let is_large = u8::from(angle > 180.0);
    let point = |radius, angle| {
        let Point { x, y } = on_circle(center, radius, angle);
        format!("{},{}", text4(x), text4(y))
    };
    let (outer_text, inner_text) = (text4(outer), text4(inner));
    format!(
        "M {}\n    A {outer_text},{outer_text},0,\n    {is_large},0,\n    {}\n  L {}\n            A {inner_text},{inner_text},0,\n            {is_large},1,\n            {} Z",
        point(outer, start),
        point(outer, end),
        point(inner, end),
        point(inner, start),
    )
}

/// `point` of d3's monotone curve: from one point to the next with the slope at each.
fn bend(path: &mut String, from: Point, to: Point, slope_from: f64, slope_to: f64) {
    let third = (to.x - from.x) / 3.0;
    let _ = write!(
        path,
        "C{},{},{},{},{},{}",
        text3(from.x + third),
        text3(from.y + third * slope_from),
        text3(to.x - third),
        text3(to.y - third * slope_to),
        text3(to.x),
        text3(to.y)
    );
}

fn sign(value: f64) -> f64 {
    if value < 0.0 { -1.0 } else { 1.0 }
}

/// The slope at the middle one of three points, so that the line never swings past any of them.
fn slope_between(before: Point, at: Point, after: Point) -> f64 {
    let (width_before, width_after) = (at.x - before.x, after.x - at.x);
    let slope_before = (at.y - before.y) / width_before;
    let slope_after = (after.y - at.y) / width_after;
    let middle =
        (slope_before * width_after + slope_after * width_before) / (width_before + width_after);
    // It is no number when one of the other two is none. The smallest of the three is none then either, and Rust's
    // `min` would pass over that.
    if middle.is_nan() {
        return 0.0;
    }
    let slope = (sign(slope_before) + sign(slope_after))
        * slope_before
            .abs()
            .min(slope_after.abs())
            .min(0.5 * middle.abs());
    if slope.is_nan() { 0.0 } else { slope }
}

fn slope_at_end(from: Point, to: Point, other: f64) -> f64 {
    let width = to.x - from.x;
    if width == 0.0 {
        other
    } else {
        (3.0 * (to.y - from.y) / width - other) / 2.0
    }
}

/// The points after the first one.
fn follow(path: &mut String, points: impl Iterator<Item = Point>) {
    let points = points.fold(Vec::<Point>::new(), |mut kept, point| {
        // A point on top of the one before it says nothing.
        if kept.last() != Some(&point) {
            kept.push(point);
        }
        kept
    });
    match points.as_slice() {
        [] | [_] => {}
        [_, last] => {
            let _ = write!(path, "L{},{}", text3(last.x), text3(last.y));
        }
        points => {
            let slopes: Vec<f64> = points
                .windows(3)
                .map(|three| slope_between(three[0], three[1], three[2]))
                .collect();
            let count = points.len();
            bend(
                path,
                points[0],
                points[1],
                slope_at_end(points[0], points[1], slopes[0]),
                slopes[0],
            );
            for index in 1..count - 2 {
                bend(
                    path,
                    points[index],
                    points[index + 1],
                    slopes[index - 1],
                    slopes[index],
                );
            }
            let last = slopes[count - 3];
            bend(
                path,
                points[count - 2],
                points[count - 1],
                last,
                slope_at_end(points[count - 2], points[count - 1], last),
            );
        }
    }
}

/// A smooth line through the points. Points that are all in one place are closed, so that something shows.
#[must_use]
pub fn line(points: &[Point]) -> String {
    let mut path = open_line(points);
    if points.windows(2).all(|two| two[0] == two[1]) && !points.is_empty() {
        path.push('Z');
    }
    path
}

fn open_line(points: &[Point]) -> String {
    let Some(first) = points.first() else {
        return String::new();
    };
    let mut path = format!("M{},{}", text3(first.x), text3(first.y));
    follow(&mut path, points.iter().copied());
    path
}

/// The area between that line and the base under it.
#[must_use]
pub fn area_under(points: &[Point], base: f64) -> String {
    let Some(last) = points.last() else {
        return String::new();
    };
    let mut path = open_line(points);
    let _ = write!(path, "L{},{}", text3(last.x), text3(base));
    follow(
        &mut path,
        points.iter().rev().map(|point| Point {
            x: point.x,
            y: base,
        }),
    );
    path.push('Z');
    path
}
