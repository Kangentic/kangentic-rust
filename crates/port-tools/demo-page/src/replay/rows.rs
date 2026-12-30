//! Writes a terminal's screen as physical rows, so that a row never runs on into the next one on a wider grid.
//!
//! Each row starts in the plain style and ends in it, and the cursor is one absolute place at the end. Nothing here says
//! which modes are on. `scripts/lib/demo-frame-serializer.js` writes the frames of the recordings in the same form, and
//! the page fits both to the visitor's grid. The walk over the cells follows `SerializeAddon.ts` of xterm.js.
//! Copyright (c) 2019 The xterm.js authors. MIT License.

use std::fmt::Write as _;

use kangentic_terminal_view::model::Content;
use kangentic_terminal_view::model::line::{Line, bg_flag, color, fg_flag};

/// Goes to the second screen, and to its first place.
const ALTERNATE: &str = "\x1b[?1049h\x1b[H";
const PLAIN: &str = "\x1b[0m";

/// Writes to text.
macro_rules! put {
    ($text:expr, $($arguments:tt)*) => {
        // Text takes everything, so there is nothing to report.
        let _: std::fmt::Result = write!($text, $($arguments)*);
    };
}

/// How a cell looks.
#[derive(Clone, Copy, Default)]
struct Style {
    fg: u32,
    bg: u32,
    is_underlined: bool,
}

impl Style {
    fn of(line: &Line, column: usize) -> Self {
        let Some(cell) = line.cell(column) else {
            return Self::default();
        };
        // A link is underlined by whoever draws it, which is no style that the agent wrote.
        let extended = line.extended(column);
        let has_look = cell.bg & bg_flag::HAS_EXTENDED == 0 || extended.underline_style() != 0;
        Self {
            fg: cell.fg,
            bg: cell.bg,
            is_underlined: cell.fg & fg_flag::UNDERLINE != 0 && has_look,
        }
    }

    const fn is_plain(self) -> bool {
        self.fg == 0 && self.bg == 0
    }

    const fn background(self) -> Color {
        Color::of(self.bg)
    }

    /// The styles that are on or off, in the order in which they are written, each with its two codes.
    const fn switches(self) -> [(bool, u8, u8); 9] {
        let (fg, bg) = (self.fg, self.bg);
        [
            (fg & fg_flag::INVERSE != 0, 7, 27),
            (fg & fg_flag::BOLD != 0, 1, 22),
            (self.is_underlined, 4, 24),
            (bg & bg_flag::OVERLINE != 0, 53, 55),
            (fg & fg_flag::BLINK != 0, 5, 25),
            (fg & fg_flag::INVISIBLE != 0, 8, 28),
            (bg & bg_flag::ITALIC != 0, 3, 23),
            (bg & bg_flag::DIM != 0, 2, 22),
            (fg & fg_flag::STRIKETHROUGH != 0, 9, 29),
        ]
    }
}

/// The two kinds of palette stay apart, because xterm.js calls them different.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Color {
    Default,
    Palette16(u32),
    Palette256(u32),
    Rgb(u32),
}

impl Color {
    const fn of(packed: u32) -> Self {
        match packed & color::MODE_MASK {
            color::PALETTE_16 => Self::Palette16(packed & 0xFF),
            color::PALETTE_256 => Self::Palette256(packed & 0xFF),
            color::RGB => Self::Rgb(packed & color::RGB_MASK),
            _ => Self::Default,
        }
    }

    /// `first` is 30 for the text and 40 for what is behind it.
    fn code(self, first: u32) -> String {
        match self {
            Self::Default => format!("{}", first + 9),
            Self::Rgb(rgb) => {
                let (red, green, blue) = (rgb >> 16 & 0xFF, rgb >> 8 & 0xFF, rgb & 0xFF);
                format!("{};2;{red};{green};{blue}", first + 8)
            }
            Self::Palette16(index) | Self::Palette256(index) => match index {
                16.. => format!("{};5;{index}", first + 8),
                8.. => format!("{}", first + 60 + (index & 7)),
                _ => format!("{}", first + index),
            },
        }
    }
}

/// The numbers of the code that turns `old` into `new`, or none when they look the same.
fn codes(new: Style, old: Style) -> Vec<String> {
    let mut codes = Vec::new();
    let is_text_changed = Color::of(new.fg) != Color::of(old.fg);
    let is_background_changed = new.background() != old.background();
    let changed: Vec<u8> = new
        .switches()
        .into_iter()
        .zip(old.switches())
        .filter(|((new, ..), (old, ..))| new != old)
        .map(|((is_on, on, off), _)| if is_on { on } else { off })
        .collect();
    if !is_text_changed && !is_background_changed && changed.is_empty() {
        return codes;
    }
    if new.is_plain() {
        if !old.is_plain() {
            codes.push("0".to_owned());
        }
        return codes;
    }
    if is_text_changed {
        codes.push(Color::of(new.fg).code(30));
    }
    if is_background_changed {
        codes.push(new.background().code(40));
    }
    codes.extend(changed.iter().map(u8::to_string));
    codes
}

/// Cells that show nothing in the style that is on. They are written when something follows them.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Gap {
    Spaces,
    Empty,
}

#[derive(Default)]
struct RowWriter {
    text: String,
    style: Style,
    gaps: Vec<(Gap, usize)>,
}

impl RowWriter {
    fn hold(&mut self, gap: Gap, count: usize) {
        match self.gaps.last_mut() {
            Some((last, held)) if *last == gap => *held += count,
            _ => self.gaps.push((gap, count)),
        }
    }

    fn has_background(&self) -> bool {
        self.style.background() != Color::Default
    }

    fn write_gaps(&mut self) {
        let has_background = self.has_background();
        for (gap, count) in self.gaps.drain(..) {
            match gap {
                Gap::Spaces => self.text.extend(std::iter::repeat_n(' ', count)),
                // Moving on leaves the cells as they are, so they get their background first.
                Gap::Empty if has_background => {
                    put!(self.text, "\x1b[{count}X\x1b[{count}C");
                }
                Gap::Empty => {
                    put!(self.text, "\x1b[{count}C");
                }
            }
        }
    }

    fn write_cell(&mut self, line: &Line, column: usize) {
        let width = line.width(column) as usize;
        // The second half of a wide letter.
        if width == 0 {
            return;
        }
        let style = Style::of(line, column);
        if line.is_space(column) && style.is_plain() {
            if !self.style.is_plain() {
                self.write_gaps();
                self.text.push_str(PLAIN);
                self.style = Style::default();
            }
            self.hold(Gap::Spaces, 1);
            return;
        }
        let is_empty = !line.has_content(column);
        let codes = codes(style, self.style);
        let is_changed = if is_empty {
            style.background() != self.style.background()
        } else {
            !codes.is_empty()
        };
        if is_changed {
            self.write_gaps();
            put!(self.text, "\x1b[{}m", codes.join(";"));
            self.style = style;
        }
        if is_empty {
            self.hold(Gap::Empty, width);
            return;
        }
        self.write_gaps();
        line.push_text(column, &mut self.text);
    }

    /// Drops the gap at the end, but for one with a background, such as the band of a changed line.
    fn finish(mut self) -> String {
        if self.has_background()
            && let Some((Gap::Empty, count)) = self.gaps.last().copied()
        {
            self.gaps.pop();
            self.write_gaps();
            put!(self.text, "\x1b[{count}X");
        }
        if !self.style.is_plain() {
            self.text.push_str(PLAIN);
        }
        self.text
    }
}

fn write_row(line: &Line) -> String {
    let mut writer = RowWriter::default();
    for column in 0..line.len() {
        writer.write_cell(line, column);
    }
    writer.finish()
}

fn whole(value: i32) -> usize {
    usize::try_from(value).unwrap_or(0)
}

/// The screen that is shown with up to `rows_above` rows above it, and the cursor's place on a grid of this size. The
/// second screen has no rows above it.
///
/// Empty rows below the text and the cursor are left out when nothing is above the screen. Else they stay, because they
/// are what moves the screen to its place.
#[must_use]
pub fn physical_rows(content: &Content, rows_above: usize) -> String {
    let buffer = content.buffer();
    let height = content.rows();
    let count = buffer.lines.len();
    let kept = if content.is_alternate() {
        count
    } else {
        count.min(rows_above + height)
    };
    let first = count - kept;
    let mut rows: Vec<String> = buffer.lines.range(first..).map(write_row).collect();
    let cursor_row = (whole(buffer.base) + whole(buffer.y)).saturating_sub(first);
    if kept <= height {
        let filled = rows.iter().rposition(|row| !row.is_empty());
        rows.truncate(cursor_row.max(filled.unwrap_or(0)) + 1);
    }
    let column = whole(buffer.x).min(content.columns() - 1);
    let row = cursor_row.saturating_sub(rows.len().saturating_sub(height));
    let start = if content.is_alternate() {
        ALTERNATE
    } else {
        ""
    };
    let rows = rows.join("\r\n");
    format!("{start}{rows}\x1b[{};{}H", row + 1, column + 1)
}
