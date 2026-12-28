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

/// The holes that touch a pane, cut to it and measured from its own corner. Both arguments are measured
/// from the window's corner.
#[cfg(any(windows, test))]
pub(crate) fn holes_in_pane(pane: Rect, holes: &[Rect]) -> Vec<Rect> {
    holes
        .iter()
        .filter(|hole| !hole.is_empty())
        .filter_map(|hole| pane.overlap(*hole))
        .map(|hole| Rect::new(hole.x - pane.x, hole.y - pane.y, hole.width, hole.height))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const PANE: Rect = Rect::new(100, 50, 400, 300);

    #[test]
    fn a_hole_is_cut_to_the_pane_and_measured_from_its_corner() {
        let menu = Rect::new(80, 100, 120, 1000);
        assert_eq!(holes_in_pane(PANE, &[menu]), [Rect::new(0, 50, 100, 250)]);
    }

    #[test]
    fn a_hole_beside_the_pane_or_with_no_size_is_left_out() {
        let beside = Rect::new(500, 50, 40, 40);
        let empty = Rect::new(150, 100, 0, 40);
        let inside_out = Rect::new(150, 100, -20, 40);
        assert!(holes_in_pane(PANE, &[beside, empty, inside_out]).is_empty());
    }

    #[test]
    fn a_hole_over_the_whole_pane_covers_it() {
        assert_eq!(
            holes_in_pane(PANE, &[Rect::new(0, 0, 2000, 2000)]),
            [Rect::new(0, 0, 400, 300)]
        );
    }

    proptest! {
        #[test]
        fn every_hole_lies_inside_the_pane(
            pane in any::<(i16, i16, u16, u16)>(),
            hole in any::<(i32, i32, i32, i32)>(),
        ) {
            let pane = Rect::new(pane.0.into(), pane.1.into(), pane.2.into(), pane.3.into());
            let hole = Rect::new(hole.0, hole.1, hole.2, hole.3);
            for cut in holes_in_pane(pane, &[hole]) {
                prop_assert!(cut.x >= 0 && cut.y >= 0 && !cut.is_empty());
                prop_assert!(cut.x + cut.width <= pane.width && cut.y + cut.height <= pane.height);
            }
        }
    }
}
