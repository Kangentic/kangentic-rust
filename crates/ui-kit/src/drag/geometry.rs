//! Points and rectangles in window coordinates.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    #[must_use]
    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub(crate) fn distance(self, other: Point) -> f64 {
        ((self.x - other.x).powi(2) + (self.y - other.y).powi(2)).sqrt()
    }
}

impl std::ops::Add for Point {
    type Output = Point;
    fn add(self, other: Point) -> Point {
        Point::new(self.x + other.x, self.y + other.y)
    }
}

impl std::ops::Sub for Point {
    type Output = Point;
    fn sub(self, other: Point) -> Point {
        Point::new(self.x - other.x, self.y - other.y)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    #[must_use]
    pub fn right(&self) -> f64 {
        self.left + self.width
    }

    #[must_use]
    pub fn bottom(&self) -> f64 {
        self.top + self.height
    }

    #[must_use]
    pub fn center(&self) -> Point {
        Point::new(self.left + self.width * 0.5, self.top + self.height * 0.5)
    }

    #[must_use]
    pub fn moved(&self, by: Point) -> Rect {
        Rect {
            left: self.left + by.x,
            top: self.top + by.y,
            ..*self
        }
    }

    #[must_use]
    pub fn contains(&self, point: Point) -> bool {
        self.top <= point.y && point.y <= self.bottom() && self.left <= point.x && point.x <= self.right()
    }

    pub(crate) fn corners(&self) -> [Point; 4] {
        [
            Point::new(self.left, self.top),
            Point::new(self.right(), self.top),
            Point::new(self.left, self.bottom()),
            Point::new(self.right(), self.bottom()),
        ]
    }
}

/// `translate3d(...) scaleX(1) scaleY(1)`, the spelling the original writes. The browser slides a
/// transform to another one only when both have the same functions, so an item at rest needs it too.
#[must_use]
pub fn transform_text(by: Point) -> String {
    format!(
        "translate3d({}px, {}px, 0) scaleX(1) scaleY(1)",
        js_round(by.x),
        js_round(by.y)
    )
}

/// How an item's move is written as a style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MoveStyle {
    /// Whole pixels, and no transform at rest. The original's `CSS.Transform.toString(transform)`.
    #[default]
    Plain,
    /// The same, with a transform that moves it nowhere at rest. The original's cards have one, so their
    /// slides start smoothly.
    RestsTransformed,
    /// The bare move, not rounded, and none at rest. The original's columns.
    Exact,
}

impl MoveStyle {
    #[must_use]
    pub fn text(self, by: Point) -> String {
        match self {
            Self::Plain | Self::RestsTransformed => transform_text(by),
            Self::Exact => format!("translate3d({}px, {}px, 0)", by.x + 0.0, by.y + 0.0),
        }
    }

    /// What it has while nothing is held.
    #[must_use]
    pub fn at_rest(self) -> Option<String> {
        (self == Self::RestsTransformed).then(|| transform_text(Point::default()))
    }
}

/// `Math.round`: a half goes up, also below zero. Never "-0", which the browser takes but no test expects.
fn js_round(value: f64) -> f64 {
    (value + 0.5).floor() + 0.0
}
