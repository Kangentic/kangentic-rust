//! What this crate needs of a terminal emulator: the cells of its two screens, and its modes.
//!
//! Colors and styles are packed as xterm.js packs them, so a grid that follows xterm hands its numbers over
//! as they are. The packing follows `common/buffer/Constants.ts` and `AttributeData.ts` there.
//! Copyright (c) 2018 The xterm.js authors. MIT License.

use super::mode_reset::TerminalCursor;

const COLOR_MODE: u32 = 0x300_0000;
const COLOR_RGB: u32 = 0x300_0000;
const PALETTE_VALUE: u32 = 0xFF;
const RGB_VALUE: u32 = 0xFF_FFFF;
const HAS_EXTENDED: u32 = 0x1000_0000;
const UNDERLINE: u32 = 0x1000_0000;
const UNDERLINE_STYLE: u32 = 0x1C00_0000;
const UNDERLINE_STYLE_SHIFT: u32 = 26;

/// Which of the two screens. A full-screen program draws on the alternate one, which has no history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Normal,
    Alternate,
}

/// The color and style of a cell.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Style {
    /// The text color, and the bits for inverse, bold, underline, blink, invisible and strikethrough.
    pub fg: u32,
    /// The color behind it, and the bits for italic, dim, protected, overline and "has an extended part".
    pub bg: u32,
    /// The extended part: the style and color of the underline. Read only when `bg` says there is one.
    pub extended: u32,
}

/// A color as a code names it. 1 of the 16 and 1 of the 256 are the same color and not equal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Color {
    Default,
    Palette16(u8),
    Palette256(u8),
    Rgb(u8, u8, u8),
}

impl Color {
    const fn of(packed: u32) -> Self {
        let [blue, green, red, _] = (packed & RGB_VALUE).to_le_bytes();
        match packed & COLOR_MODE {
            0 => Self::Default,
            COLOR_RGB => Self::Rgb(red, green, blue),
            0x100_0000 => Self::Palette16((packed & PALETTE_VALUE) as u8),
            _ => Self::Palette256((packed & PALETTE_VALUE) as u8),
        }
    }
}

/// A style that is on or off, with the codes that switch it, in the order the original writes them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Flag {
    Inverse,
    Bold,
    Overline,
    Blink,
    Invisible,
    Italic,
    Dim,
    Strikethrough,
}

/// How a cell is underlined.
///
/// The screen alignment test (`ESC # 8`) leaves cells that are marked as underlined and have no style of
/// underline. The original has its own answer for those, so the mark is kept apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Underline {
    pub mark: UnderlineMark,
    /// 0 none, 1 single, 2 double, 3 curly, 4 dotted, 5 dashed.
    pub style: u32,
    pub color: Color,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UnderlineMark {
    None,
    WithoutStyle,
    WithStyle,
}

impl Underline {
    /// Whether two cells are underlined the same, with their marks left out.
    pub(super) fn looks_like(self, other: Self) -> bool {
        let is_plain = |underline: Self| underline.mark == UnderlineMark::None;
        (is_plain(self) && is_plain(other))
            || (self.style == other.style && self.color == other.color)
    }
}

impl Style {
    pub(super) const fn foreground(self) -> Color {
        Color::of(self.fg)
    }

    pub(super) const fn background(self) -> Color {
        Color::of(self.bg)
    }

    pub(super) const fn is_default(self) -> bool {
        self.fg == 0 && self.bg == 0
    }

    pub(super) const fn has(self, flag: Flag) -> bool {
        let bit = match flag {
            Flag::Inverse => self.fg & 0x400_0000,
            Flag::Bold => self.fg & 0x800_0000,
            Flag::Blink => self.fg & 0x2000_0000,
            Flag::Invisible => self.fg & 0x4000_0000,
            Flag::Strikethrough => self.fg & 0x8000_0000,
            Flag::Italic => self.bg & 0x400_0000,
            Flag::Dim => self.bg & 0x800_0000,
            Flag::Overline => self.bg & 0x4000_0000,
        };
        bit != 0
    }

    pub(super) const fn underline(self) -> Underline {
        let is_marked = self.fg & UNDERLINE != 0;
        let is_extended = self.bg & HAS_EXTENDED != 0;
        let extended_style = (self.extended & UNDERLINE_STYLE) >> UNDERLINE_STYLE_SHIFT;
        Underline {
            mark: match (is_extended && extended_style != 0, is_marked) {
                (true, _) => UnderlineMark::WithStyle,
                (false, true) => UnderlineMark::WithoutStyle,
                (false, false) => UnderlineMark::None,
            },
            style: match (is_marked, is_extended) {
                (false, _) => 0,
                (true, false) => 1,
                (true, true) => extended_style,
            },
            color: if is_extended {
                Color::of(self.extended)
            } else {
                self.foreground()
            },
        }
    }
}

/// Which mouse events a program asked for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MouseTracking {
    #[default]
    None,
    X10,
    Vt200,
    Drag,
    Any,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a mode of the terminal, on or off by itself"
)]
pub struct GridModes {
    pub application_cursor_keys: bool,
    pub application_keypad: bool,
    pub bracketed_paste: bool,
    pub insert: bool,
    pub origin: bool,
    pub reverse_wraparound: bool,
    pub send_focus: bool,
    pub wraparound: bool,
    pub mouse_tracking: MouseTracking,
    pub show_cursor: bool,
}

/// One line of cells. A character two columns wide is followed by a cell of width 0.
pub trait GridLine {
    /// How many cells it has. A line can be longer than the screen is wide.
    fn cell_count(&self) -> usize;

    /// The line continues the one above it.
    fn is_wrapped(&self) -> bool;

    /// The columns the character of a cell takes. An empty cell takes 1.
    fn width(&self, column: usize) -> usize;

    fn style(&self, column: usize) -> Style;

    /// Adds the text of a cell. An empty cell adds nothing.
    fn push_text(&self, column: usize, text: &mut String);

    /// Something was printed in the cell, a space included.
    fn has_text(&self, column: usize) -> bool;
}

/// A terminal emulator without a window.
///
/// It behaves like `Terminal` of `@xterm/headless` 6.1, with:
///
/// - as many lines of history as the frame is told to keep,
/// - the character widths of Unicode 11 (`activateUnicode11` in the original),
/// - links left out (`OSC 8`). The original turns them off, because the frame could not write them back,
/// - no answers to a program's questions, which another terminal gives. Only [`Grid::answer`] has one.
pub trait Grid {
    type Line<'a>: GridLine
    where
        Self: 'a;

    fn write(&mut self, text: &str);

    fn resize(&mut self, columns: usize, rows: usize);

    /// Cuts each line of the alternate screen that is longer than the screen is wide, with the style of an
    /// empty cell. xterm keeps the rest of the line, and a wider screen would show it again.
    fn cut_alternate_lines(&mut self);

    fn columns(&self) -> usize;

    fn rows(&self) -> usize;

    /// The screen that is shown.
    fn active(&self) -> Screen;

    /// All lines of a screen, its history included.
    fn line_count(&self, screen: Screen) -> usize;

    /// A line of a screen, from the oldest of its history.
    fn line(&self, screen: Screen, index: usize) -> Option<Self::Line<'_>>;

    /// The line at the top of a screen when it is scrolled to its end.
    fn base(&self, screen: Screen) -> usize;

    /// Where the cursor is, below [`base`](Self::base). Its column is one past the last when the next
    /// character starts a new line.
    fn cursor(&self, screen: Screen) -> TerminalCursor;

    /// The first and the last row that scroll on the screen that is shown.
    fn margins(&self) -> (usize, usize);

    /// The style the next character gets.
    fn style(&self) -> Style;

    fn modes(&self) -> GridModes;

    /// What a terminal in a window would say to this question of a program, a whole code. `None` when it would say
    /// nothing. For a console that leaves its programs' questions to the app, which the original has none of.
    fn answer(&mut self, _question: &str) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{Style, UNDERLINE, UnderlineMark};

    /// The screen alignment test leaves such a cell. The original draws a single line under it
    /// (`getUnderlineStyle` of its terminal, when the cell has no extended part).
    #[test]
    fn a_cell_marked_as_underlined_with_no_style_of_its_own_has_a_single_line() {
        let marked = Style {
            fg: UNDERLINE,
            ..Style::default()
        };
        let underline = marked.underline();
        assert_eq!(underline.style, 1);
        assert_eq!(underline.mark, UnderlineMark::WithoutStyle);
        assert_eq!(Style::default().underline().style, 0);
    }
}
