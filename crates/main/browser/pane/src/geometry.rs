use serde::{Deserialize, Serialize};

/// A rectangle in physical pixels. A screen that measures in CSS pixels multiplies by the window's scale
/// first.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    #[must_use]
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.width <= 0 || self.height <= 0
    }

    /// The part both rectangles cover, or `None` when they do not overlap.
    #[must_use]
    pub fn overlap(self, other: Self) -> Option<Self> {
        let left = self.x.max(other.x);
        let top = self.y.max(other.y);
        let right = self
            .x
            .saturating_add(self.width)
            .min(other.x.saturating_add(other.width));
        let bottom = self
            .y
            .saturating_add(self.height)
            .min(other.y.saturating_add(other.height));
        let shared = Self::new(
            left,
            top,
            right.saturating_sub(left),
            bottom.saturating_sub(top),
        );
        (!shared.is_empty()).then_some(shared)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const PANE: Rect = Rect::new(100, 50, 400, 300);

    #[test]
    fn two_rectangles_share_the_part_that_both_cover() {
        let menu = Rect::new(80, 100, 120, 1000);
        assert_eq!(PANE.overlap(menu), Some(Rect::new(100, 100, 100, 250)));
        assert_eq!(PANE.overlap(Rect::new(0, 0, 2000, 2000)), Some(PANE));
        // Side by side, with no pixel in common.
        assert_eq!(PANE.overlap(Rect::new(500, 50, 40, 40)), None);
    }

    proptest! {
        #[test]
        fn what_two_share_lies_inside_the_first(
            first in any::<(i16, i16, u16, u16)>(),
            second in any::<(i32, i32, i32, i32)>(),
        ) {
            let first = Rect::new(first.0.into(), first.1.into(), first.2.into(), first.3.into());
            let second = Rect::new(second.0, second.1, second.2, second.3);
            if let Some(shared) = first.overlap(second) {
                prop_assert!(shared.x >= first.x && shared.y >= first.y && !shared.is_empty());
                prop_assert!(shared.x + shared.width <= first.x + first.width);
                prop_assert!(shared.y + shared.height <= first.y + first.height);
            }
        }
    }
}
