//! Which color the window of the app's own page has below the page, and who paints it. Windows keeps both as one number beside the
//! window.

/// Beside the color: the page's program has not begun.
const BARE: usize = 1 << 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FirstColor(usize);

impl FirstColor {
    /// `has_begun` says whether the page's program has. It can begin before its window gets a color.
    pub(crate) fn new([red, green, blue]: [u8; 3], has_begun: bool) -> Self {
        let bare = if has_begun { 0 } else { BARE };
        Self(u32::from_le_bytes([red, green, blue, 0]) as usize | bare)
    }

    /// The page's program begins.
    pub(crate) fn begun(self) -> Self {
        Self(self.0 & !BARE)
    }

    /// The page is nothing but its color, so Chromium has nothing to paint.
    pub(crate) fn is_all(self) -> bool {
        self.0 & BARE != 0
    }

    /// As Windows writes a color: blue, green, red.
    pub(crate) fn color(self) -> u32 {
        (self.0 & !BARE) as u32
    }

    pub(crate) fn number(self) -> usize {
        self.0
    }

    pub(crate) fn of_number(number: usize) -> Self {
        Self(number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_all_color_until_its_program_begins() {
        let first = FirstColor::new([1, 2, 3], false);
        assert!(first.is_all());
        assert_eq!(first.color(), 0x03_02_01);
        assert_eq!(FirstColor::of_number(first.number()), first);

        let begun = first.begun();
        assert!(!begun.is_all());
        assert_eq!(begun.color(), 0x03_02_01);
    }

    /// Nothing would ever say again that it began, and the page would stay plain.
    #[test]
    fn a_color_that_comes_after_the_program_began_leaves_the_page_to_chromium() {
        let late = FirstColor::new([255, 255, 255], true);
        assert!(!late.is_all());
        assert_eq!(late.color(), 0xFF_FF_FF);
        assert_eq!(late.begun(), late);
    }
}
