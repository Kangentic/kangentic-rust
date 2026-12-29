//! The mouse and the fingers, as numbers.

use super::geometry::{Point, Size};

/// Who presses: a finger, or the mouse for `None`.
pub type Finger = Option<i32>;

/// The mouse or a finger, and where it is in the window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pointer {
    pub finger: Finger,
    pub client: Point,
}

pub fn has(pointers: &[Pointer], finger: Finger) -> bool {
    pointers.iter().any(|pointer| pointer.finger == finger)
}

/// Where the canvas is in the window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub left: f64,
    pub top: f64,
    pub size: Size,
}

impl Area {
    pub fn inside(self, client: Point) -> Point {
        Point {
            x: client.x - self.left,
            y: client.y - self.top,
        }
    }
}

/// Multiplied out as in the original, whose zoom is the root of two of these. Another way gives another last digit.
#[expect(
    clippy::suboptimal_flops,
    reason = "it has to round as the original does"
)]
pub fn squared_distance(from: Point, to: Point) -> f64 {
    let (x, y) = (to.x - from.x, to.y - from.y);
    x * x + y * y
}

/// What a press on the canvas is made on, and with what.
#[derive(Debug, Clone, Copy, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a fact of its own about one press"
)]
pub struct Press {
    /// The button of the mouse. A finger is the first one.
    pub button: i16,
    pub is_ctrl: bool,
    pub is_space_held: bool,
    pub is_linking: bool,
    pub is_on_card: bool,
    pub is_on_line: bool,
    pub is_in_nopan: bool,
}

impl Press {
    /// Whether it takes hold of the canvas. The middle button does on a card and a line too.
    pub const fn moves_canvas(self) -> bool {
        if self.button == 1 && (self.is_on_card || self.is_on_line) {
            return true;
        }
        !self.is_linking
            && !self.is_in_nopan
            && (!self.is_ctrl || self.is_space_held)
            && self.button <= 1
    }
}
