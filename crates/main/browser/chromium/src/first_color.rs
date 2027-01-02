//! Which color the window of the app's own page has below the page, and who paints it. Windows keeps both as one number beside the
//! window.

/// Beside the color: the page's program has not begun.
const BARE: usize = 1 << 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FirstColor(usize);

impl FirstColor {
    /// The color that a window gets, after the one it had.
    pub(crate) fn after(had: Option<Self>, [red, green, blue]: [u8; 3]) -> Self {
        let bare = had.map_or(BARE, |Self(had)| had & BARE);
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
        let first = FirstColor::after(None, [1, 2, 3]);
        assert!(first.is_all());
        assert_eq!(first.color(), 0x03_02_01);

        let other = FirstColor::after(Some(first), [4, 5, 6]);
        assert!(other.is_all(), "another theme does not begin it");
        assert_eq!(other.color(), 0x06_05_04);
        assert_eq!(FirstColor::of_number(other.number()), other);

        let begun = other.begun();
        assert!(!begun.is_all());
        assert_eq!(begun.color(), 0x06_05_04);
        let later = FirstColor::after(Some(begun), [255, 255, 255]);
        assert!(!later.is_all(), "a new theme does not take it back");
        assert_eq!(later.color(), 0xFF_FF_FF);
    }
}
