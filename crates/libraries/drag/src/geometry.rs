//! Points and rectangles in window coordinates.

use kangentic_shared_domain::js;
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
        self.top <= point.y
            && point.y <= self.bottom()
            && self.left <= point.x
            && point.x <= self.right()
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
    scaled_transform_text(by, 1.0, 1.0)
}

/// The same for an item that is stretched to the size of the one it is over.
#[must_use]
pub fn scaled_transform_text(by: Point, scale_x: f64, scale_y: f64) -> String {
    format!(
        "translate3d({}px, {}px, 0) scaleX({scale_x}) scaleY({scale_y})",
        whole(by.x),
        whole(by.y)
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
    /// Whole pixels, no transform at rest, and a transition that changes everything at once. The original's
    /// rows of projects have it after each drawing of their list, so the color under the pointer does not fade. They lose
    /// it when a row is drawn alone, until the list is drawn again. Here they have it always.
    RestsStill,
}

impl MoveStyle {
    #[must_use]
    pub fn text(self, by: Point) -> String {
        match self {
            Self::Plain | Self::RestsTransformed | Self::RestsStill => transform_text(by),
            Self::Exact => format!("translate3d({}px, {}px, 0)", by.x + 0.0, by.y + 0.0),
        }
    }

    /// What it has while nothing is held.
    #[must_use]
    pub fn at_rest(self) -> Option<String> {
        (self == Self::RestsTransformed).then(|| transform_text(Point::default()))
    }

    /// The transition it has while it does not slide.
    #[must_use]
    pub fn transition_at_rest(self) -> Option<&'static str> {
        (self == Self::RestsStill).then_some("transform 0ms linear")
    }
}

/// Never "-0", as JavaScript writes a zero.
fn whole(value: f64) -> f64 {
    js::round(value) + 0.0
}
