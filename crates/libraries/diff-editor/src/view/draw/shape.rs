//! Whether both texts are side by side, and how wide each is. A port of parts of `diffEditorOptions.js`,
//! `diffEditorWidget.js` and `diffEditorSash.js`.

use crate::view::options::Options;
use crate::view::scroll::float;

/// How wide the marks beside both texts are.
pub const OVERVIEW: i64 = 30;
/// The least width of a side.
const NARROWEST: f64 = 100.0;
/// Up to this width both texts are shown in one, when that is allowed.
const INLINE_UP_TO: f64 = 900.0;

/// How wide both texts are together.
#[must_use]
pub fn width_for_texts(width: f64) -> f64 {
    width - float(OVERVIEW)
}

/// Where the bar between the texts is. `split` is where it was dragged to, as a part of the width: `_computeSashLeft`.
#[must_use]
pub fn sash_left(width: f64, split: Option<f64>) -> f64 {
    let width = width_for_texts(width);
    let middle = (0.5 * width).floor();
    if width <= NARROWEST * 2.0 {
        return middle;
    }
    (split.unwrap_or(0.5) * width)
        .floor()
        .clamp(NARROWEST, width - NARROWEST)
}

/// `stays_inline` is of one that was made wider by hand.
#[must_use]
pub fn is_side_by_side(options: &Options, width: f64, stays_inline: bool) -> bool {
    let is_narrow = options.is_inline_when_narrow && width <= INLINE_UP_TO;
    options.is_side_by_side && !is_narrow && !stays_inline
}

/// Where each text starts, and how wide it is. `left` is the width of the original: `_layoutInfo`.
#[must_use]
pub fn places(width: f64, left: f64) -> [(f64, f64); 2] {
    [(0.0, left), (left, width_for_texts(width) - left)]
}

/// A size that is changing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Resize {
    /// How wide it was before.
    from: Option<f64>,
    by_pointer: bool,
    /// How often the window changed its size. Once is no drag.
    pub window_changes: usize,
    pub is_down: bool,
}

impl Resize {
    /// Whether the viewer stays inline from a new width on, however wide it gets. Nothing when that is as before.
    pub fn stays_inline(&mut self, old: f64, new: f64, options: &Options) -> Option<bool> {
        let from = *self.from.get_or_insert(old);
        self.by_pointer |= self.is_down;
        let is_by_hand = self.by_pointer || self.window_changes > 1;
        if new <= INLINE_UP_TO {
            return Some(false);
        }
        let was_inline = from <= INLINE_UP_TO;
        let can_be_both = options.is_side_by_side && options.is_inline_when_narrow;
        (is_by_hand && was_inline && can_be_both).then_some(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compare::Algorithm;
    use crate::tokens::Theme;

    fn options(is_side_by_side: bool, is_inline_when_narrow: bool) -> Options {
        Options {
            is_side_by_side,
            is_inline_when_narrow,
            wraps: false,
            ignores_trim_whitespace: false,
            hides_unchanged: false,
            has_sticky_lines: true,
            algorithm: Algorithm::Advanced,
            max_computation_time: 5000.0,
            theme: Theme::Dark,
            font_family: String::new(),
        }
    }

    #[test]
    fn the_bar_keeps_a_hundred_pixels_on_each_side() {
        let all = [
            (940.0, None, 455.0),
            (941.0, None, 455.0),
            (940.0, Some(0.25), 227.0),
            (940.0, Some(0.01), 100.0),
            (940.0, Some(-1.0), 100.0),
            (940.0, Some(0.99), 810.0),
            // With no room for two of them it is in the middle, wherever it was dragged to.
            (230.0, Some(0.9), 100.0),
            (180.0, Some(0.9), 75.0),
            (231.0, Some(0.9), 101.0),
        ];
        for (width, split, left) in all {
            assert_eq!(
                sash_left(width, split).total_cmp(&left),
                std::cmp::Ordering::Equal,
                "{width} {split:?}"
            );
        }
    }

    #[test]
    fn both_texts_are_in_one_up_to_nine_hundred_pixels() {
        let shapes = |side_by_side, when_narrow, stays| {
            [900.0, 901.0]
                .map(|width| is_side_by_side(&options(side_by_side, when_narrow), width, stays))
        };
        assert_eq!(shapes(true, true, false), [false, true]);
        assert_eq!(shapes(true, false, false), [true, true]);
        assert_eq!(shapes(true, true, true), [false, false]);
        assert_eq!(shapes(false, true, false), [false, false]);
    }

    #[test]
    fn the_changed_text_has_what_is_left() {
        let expected = [(0.0, 455.0), (455.0, 455.0)];
        assert_eq!(
            format!("{:?}", places(940.0, 455.0)),
            format!("{expected:?}")
        );
        let inline = [(0.0, 44.0), (44.0, 866.0)];
        assert_eq!(format!("{:?}", places(940.0, 44.0)), format!("{inline:?}"));
    }

    #[test]
    fn it_stays_inline_only_when_it_was_made_wider_by_hand() {
        let both = options(true, true);
        let by_pointer = Resize {
            is_down: true,
            ..Resize::default()
        };
        assert_eq!(
            by_pointer.clone().stays_inline(800.0, 1000.0, &both),
            Some(true)
        );
        assert_eq!(
            by_pointer.clone().stays_inline(900.0, 901.0, &both),
            Some(true)
        );
        assert_eq!(by_pointer.clone().stays_inline(901.0, 1000.0, &both), None);
        assert_eq!(
            by_pointer.clone().stays_inline(1000.0, 900.0, &both),
            Some(false)
        );
        assert_eq!(
            by_pointer
                .clone()
                .stays_inline(800.0, 1000.0, &options(false, true)),
            None
        );
        assert_eq!(
            by_pointer
                .clone()
                .stays_inline(800.0, 1000.0, &options(true, false)),
            None
        );
        assert_eq!(Resize::default().stays_inline(800.0, 1000.0, &both), None);
        let window = |window_changes| Resize {
            window_changes,
            ..Resize::default()
        };
        assert_eq!(window(1).stays_inline(800.0, 1000.0, &both), None);
        assert_eq!(window(2).stays_inline(800.0, 1000.0, &both), Some(true));
    }

    #[test]
    fn a_drag_counts_from_where_it_began() {
        let both = options(true, true);
        let mut resize = Resize {
            is_down: true,
            ..Resize::default()
        };
        assert_eq!(resize.stays_inline(890.0, 895.0, &both), Some(false));
        // The button is up, and the page still catches up with its size.
        resize.is_down = false;
        assert_eq!(resize.stays_inline(895.0, 950.0, &both), Some(true));
        assert_eq!(resize.stays_inline(950.0, 1000.0, &both), Some(true));
    }
}
