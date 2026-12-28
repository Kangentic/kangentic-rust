//! Presses of the mouse that follow one another, and how fast a text scrolls while the mouse is held outside of it.
//! Parts of `mouseHandler.js` and `dragScrolling.js`.

use crate::ranges::Position;

/// Two presses further apart than this are not one double click, in milliseconds.
const TOGETHER: f64 = 400.0;

/// Counts the presses at one place: `MouseDownState.trySetCount`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Presses {
    count: usize,
    place: Option<Position>,
    at_place: usize,
    time: f64,
}

impl Presses {
    /// The how many-th press this is. `counted` is what the browser says, and `now` is in milliseconds.
    pub fn next(&mut self, counted: usize, place: Position, now: f64) -> usize {
        let counted = if now - self.time > TOGETHER {
            1
        } else {
            counted
        };
        self.time = now;
        self.at_place = if self.place == Some(place) {
            self.at_place + 1
        } else {
            1
        };
        self.place = Some(place);
        self.count = counted.min(self.count + 1).min(self.at_place);
        self.count
    }
}

/// How many rows or characters to scroll in a second. `distance` is how far outside the mouse is, and `view` how much is
/// in view, both counted in the same: `_getScrollSpeed`.
#[must_use]
pub fn speed_outside(distance: f64, view: f64) -> f64 {
    if distance <= 1.5 {
        (view * (1.0 + distance)).max(30.0)
    } else if distance <= 3.0 {
        (view * (2.0 + distance)).max(60.0)
    } else {
        (view * (7.0 + distance)).max(200.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_presses_at_one_place_that_come_soon_after_each_other() {
        let mut presses = Presses::default();
        let (here, there) = (Position::new(1, 1), Position::new(1, 2));
        assert_eq!(presses.next(1, here, 1000.0), 1);
        assert_eq!(presses.next(2, here, 1200.0), 2);
        assert_eq!(presses.next(3, here, 1400.0), 3);
        // The mouse moved a little, which the browser still counts.
        assert_eq!(presses.next(4, there, 1500.0), 1);
        assert_eq!(presses.next(5, there, 1600.0), 2);
        assert_eq!(presses.next(6, there, 2001.0), 1);
    }
}
