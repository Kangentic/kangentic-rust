//! Writes the screens of a terminal as the text that draws them again.
//!
//! Follows `SerializeAddon.ts` of xterm.js 0.15, without its HTML and its options.
//! Copyright (c) 2019 The xterm.js authors. MIT License.

use std::fmt::{self, Write as _};

use super::grid::{
    Color, Flag, Grid, GridLine, GridModes, MouseTracking, Screen, Style, UnderlineMark,
};

/// Writes to text, which cannot fail.
macro_rules! put {
    ($text:expr, $($arguments:tt)*) => {
        // `String` takes everything, so there is nothing to report.
        let _: fmt::Result = write!($text, $($arguments)*);
    };
}

/// Everything a window needs to show `grid` as it is, with up to `history` lines above the normal screen.
pub(super) fn serialize(grid: &impl Grid, history: usize) -> String {
    let mut text = String::new();
    write_screen(grid, Screen::Normal, Some(history), &mut text);
    if grid.active() == Screen::Alternate {
        text.push_str("\x1b[?1049h\x1b[H");
        write_screen(grid, Screen::Alternate, None, &mut text);
    }
    write_modes(grid.modes(), &mut text);
    let (top, bottom) = grid.margins();
    if top != 0 || bottom + 1 != grid.rows() {
        put!(text, "\x1b[{};{}r", top + 1, bottom + 1);
    }
    text
}

fn write_modes(modes: GridModes, text: &mut String) {
    let mouse = match modes.mouse_tracking {
        MouseTracking::None => "",
        MouseTracking::X10 => "\x1b[?9h",
        MouseTracking::Vt200 => "\x1b[?1000h",
        MouseTracking::Drag => "\x1b[?1002h",
        MouseTracking::Any => "\x1b[?1003h",
    };
    let codes = [
        (modes.application_cursor_keys, "\x1b[?1h"),
        (modes.application_keypad, "\x1b[?66h"),
        (modes.bracketed_paste, "\x1b[?2004h"),
        (modes.insert, "\x1b[4h"),
        (modes.origin, "\x1b[?6h"),
        (modes.reverse_wraparound, "\x1b[?45h"),
        (modes.send_focus, "\x1b[?1004h"),
        (!modes.wraparound, "\x1b[?7l"),
        (true, mouse),
        (!modes.show_cursor, "\x1b[?25l"),
    ];
    text.extend(
        codes
            .into_iter()
            .filter(|(is_on, _)| *is_on)
            .map(|(_, code)| code),
    );
}

fn write_screen(grid: &impl Grid, screen: Screen, history: Option<usize>, text: &mut String) {
    let count = grid.line_count(screen);
    let rows = history.map_or(count, |history| (history + grid.rows()).min(count));
    let mut writer = ScreenWriter::new(grid, screen, count - rows);
    for row in count - rows..count {
        writer.write_line(row, row + 1 == count);
    }
    writer.finish(count, text);
}

/// A place in the lines of a screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place {
    row: usize,
    column: usize,
}

/// One line of the answer, and what goes between it and the next.
#[derive(Debug, Default)]
struct WrittenLine {
    text: String,
    separator: String,
}

struct ScreenWriter<'a, G> {
    grid: &'a G,
    screen: Screen,
    first_row: usize,
    lines: Vec<WrittenLine>,
    current: String,
    /// Empty cells that are not written yet. They become a move, or an erase when they have a color.
    empty_cells: usize,
    /// The style a terminal that read this far would have, and the cell it came from.
    style: Style,
    style_place: Place,
    /// The style of the empty cells a new line starts with, once the screen scrolls.
    background: Style,
    /// Where the cursor of such a terminal would be.
    cursor: Place,
    /// The same after the last text, before the line ends that followed it.
    content_cursor: Place,
}

impl<'a, G: Grid> ScreenWriter<'a, G> {
    const fn new(grid: &'a G, screen: Screen, first_row: usize) -> Self {
        let start = Place {
            row: first_row,
            column: 0,
        };
        let plain = Style {
            fg: 0,
            bg: 0,
            extended: 0,
        };
        Self {
            grid,
            screen,
            first_row,
            lines: Vec::new(),
            current: String::new(),
            empty_cells: 0,
            style: plain,
            style_place: Place { row: 0, column: 0 },
            background: plain,
            cursor: start,
            content_cursor: start,
        }
    }

    fn write_line(&mut self, row: usize, is_last: bool) {
        let grid = self.grid;
        let Some(line) = grid.line(self.screen, row) else {
            return;
        };
        let length = line.cell_count().min(grid.columns());
        for column in 0..length {
            self.write_cell(&line, Place { row, column });
        }
        if self.empty_cells > 0 && self.has_colored_background() {
            put!(self.current, "\x1b[{}X", self.empty_cells);
        }
        let separator = if is_last {
            String::new()
        } else {
            self.separator(&line, length, row)
        };
        self.empty_cells = 0;
        self.lines.push(WrittenLine {
            text: std::mem::take(&mut self.current),
            separator,
        });
    }

    fn has_colored_background(&self) -> bool {
        self.style.background() != self.background.background()
    }

    fn write_cell(&mut self, line: &G::Line<'_>, place: Place) {
        let width = line.width(place.column);
        if width == 0 {
            return;
        }
        let style = line.style(place.column);
        let is_empty = !line.has_text(place.column);
        // An empty cell shows its background and nothing else of its style.
        let is_changed = if is_empty {
            style.background() != self.style.background()
        } else {
            style != self.style && !style_codes(style, self.style).is_empty()
        };
        if is_changed {
            if self.empty_cells > 0 {
                if self.has_colored_background() {
                    put!(self.current, "\x1b[{}X", self.empty_cells);
                }
                put!(self.current, "\x1b[{}C", self.empty_cells);
                self.empty_cells = 0;
            }
            self.cursor = place;
            self.content_cursor = place;
            put!(self.current, "\x1b[{}m", style_codes(style, self.style));
            self.style = style;
            self.style_place = place;
        }
        if is_empty {
            self.empty_cells += width;
            return;
        }
        if self.empty_cells > 0 {
            if self.has_colored_background() {
                put!(self.current, "\x1b[{}X", self.empty_cells);
            }
            put!(self.current, "\x1b[{}C", self.empty_cells);
            self.empty_cells = 0;
        }
        line.push_text(place.column, &mut self.current);
        self.cursor = Place {
            row: place.row,
            column: place.column + width,
        };
        self.content_cursor = self.cursor;
    }

    /// What moves a terminal from the end of `row` to the start of the next line.
    fn separator(&mut self, line: &G::Line<'_>, length: usize, row: usize) -> String {
        let grid = self.grid;
        if row - self.first_row >= grid.rows() {
            // From here on each new line scrolls the screen, and takes the background that is set.
            let Place { row, column } = self.style_place;
            if let Some(line) = grid.line(self.screen, row)
                && column < line.cell_count()
            {
                self.background = line.style(column);
            }
        }
        let next_start = Place {
            row: row + 1,
            column: 0,
        };
        let next = grid.line(self.screen, row + 1).filter(GridLine::is_wrapped);
        let Some(next) = next else {
            self.cursor = next_start;
            return "\r\n".to_owned();
        };
        if self.wraps_by_itself(line, length, &next) {
            return String::new();
        }
        // The text would not reach the next line by itself. This prints until it does, takes that back, and
        // empties the cells again that it printed over.
        let empty = self.empty_cells;
        let mut separator = "-".repeat(empty + 1);
        separator.push_str("\x1b[1D\x1b[1X");
        if empty > 0 {
            let text_length = length.saturating_sub(empty);
            separator.push_str("\x1b[A");
            if text_length > 0 {
                put!(separator, "\x1b[{text_length}C");
            }
            put!(separator, "\x1b[{empty}X");
            if text_length > 0 {
                put!(separator, "\x1b[{text_length}D");
            }
            separator.push_str("\x1b[B");
        }
        self.cursor = next_start;
        self.content_cursor = next_start;
        separator
    }

    /// Whether printing the next line's first character starts that line.
    fn wraps_by_itself(&self, line: &G::Line<'_>, length: usize, next: &G::Line<'_>) -> bool {
        let is_wide = next.width(0) > 1;
        if !next.has_text(0) || self.empty_cells > usize::from(is_wide) {
            return false;
        }
        let background = next.style(0).background();
        let is_filled = |from_end: usize| {
            length.checked_sub(from_end).is_some_and(|column| {
                (line.has_text(column) || line.width(column) == 0)
                    && line.style(column).background() == background
            })
        };
        let has_same_background = |from_end: usize| {
            length
                .checked_sub(from_end)
                .is_some_and(|column| line.style(column).background() == background)
        };
        is_filled(1) || (is_wide && is_filled(2) && has_same_background(1))
    }

    fn finish(self, count: usize, text: &mut String) {
        let grid = self.grid;
        let mut line_count = self.lines.len();
        let mut cursor = self.cursor;
        if count - self.first_row <= grid.rows() {
            // Nothing scrolls, so the empty lines at the end can go.
            line_count = self.content_cursor.row + 1 - self.first_row;
            cursor = self.content_cursor;
        }
        for (index, line) in self.lines.iter().take(line_count).enumerate() {
            text.push_str(&line.text);
            if index + 1 < line_count {
                text.push_str(&line.separator);
            }
        }
        let place = grid.cursor(self.screen);
        write_move(
            text,
            cursor.row,
            grid.base(self.screen) + place.row,
            'B',
            'A',
        );
        write_move(text, cursor.column, place.col, 'C', 'D');
        let codes = style_codes(grid.style(), self.style);
        if !codes.is_empty() {
            put!(text, "\x1b[{codes}m");
        }
    }
}

fn write_move(text: &mut String, from: usize, to: usize, forward: char, back: char) {
    if to > from {
        put!(text, "\x1b[{}{forward}", to - from);
    } else if from > to {
        put!(text, "\x1b[{}{back}", from - to);
    }
}

/// The numbers of the code that turns the style `old` into `new`, or nothing when they look the same.
///
/// `ESC [ 22 m` ends bold and dim together, so the one that stays is turned on again after it.
fn style_codes(new: Style, old: Style) -> String {
    let mut codes = String::new();
    let mut add = |code: fmt::Arguments<'_>| {
        if !codes.is_empty() {
            codes.push(';');
        }
        put!(codes, "{code}");
    };
    let is_same = |flag: Flag| new.has(flag) == old.has(flag);
    let flags = [
        (Flag::Overline, 53, 55),
        (Flag::Blink, 5, 25),
        (Flag::Invisible, 8, 28),
        (Flag::Italic, 3, 23),
        (Flag::Dim, 2, 22),
        (Flag::Strikethrough, 9, 29),
    ];
    let underline = new.underline();
    let has_new_underline = !underline.looks_like(old.underline());
    let has_new_flags = !is_same(Flag::Inverse)
        || !is_same(Flag::Bold)
        || underline.mark != old.underline().mark
        || has_new_underline
        || flags.iter().any(|(flag, _, _)| !is_same(*flag));
    let has_new_text_color = new.foreground() != old.foreground();
    let has_new_background = new.background() != old.background();
    if !has_new_flags && !has_new_text_color && !has_new_background {
        return codes;
    }
    if new.is_default() {
        if !old.is_default() {
            add(format_args!("0"));
        }
        return codes;
    }
    if has_new_text_color {
        add_color(&mut add, new.foreground(), 30);
    }
    if has_new_background {
        add_color(&mut add, new.background(), 40);
    }
    let mut switch = |flag: Flag, on: u8, off: u8| {
        if !is_same(flag) {
            add(format_args!("{}", if new.has(flag) { on } else { off }));
        }
    };
    switch(Flag::Inverse, 7, 27);
    let ends = |flag: Flag| old.has(flag) && !new.has(flag);
    let (ends_bold, ends_dim) = (ends(Flag::Bold), ends(Flag::Dim));
    // Bold that begins where dim ends comes after the code that ends dim.
    if !(ends_dim && new.has(Flag::Bold)) {
        switch(Flag::Bold, 1, 22);
    }
    if has_new_underline {
        match (underline.style, underline.color) {
            (0, _) => add(format_args!("24")),
            (1, Color::Default) => add(format_args!("4")),
            (style, color) => {
                add(format_args!("4:{style}"));
                match color {
                    Color::Default => {}
                    Color::Rgb(red, green, blue) => add(format_args!("58:2::{red}:{green}:{blue}")),
                    Color::Palette16(index) | Color::Palette256(index) => {
                        add(format_args!("58:5:{index}"))
                    }
                }
            }
        }
    } else if underline.mark != old.underline().mark {
        let is_on = underline.mark != UnderlineMark::None;
        add(format_args!("{}", if is_on { 4 } else { 24 }));
    }
    for (flag, on, off) in flags {
        if flag == Flag::Dim && (ends_bold || ends_dim) {
            if ends_dim {
                add(format_args!("22"));
            }
            for (weight, on) in [(Flag::Bold, 1), (Flag::Dim, 2)] {
                if new.has(weight) {
                    add(format_args!("{on}"));
                }
            }
        } else if !is_same(flag) {
            add(format_args!("{}", if new.has(flag) { on } else { off }));
        }
    }
    codes
}

/// The codes of a color. `first` is 30 for the text and 40 for the background.
fn add_color(add: &mut impl FnMut(fmt::Arguments<'_>), color: Color, first: u8) {
    match color {
        Color::Default => add(format_args!("{}", first + 9)),
        Color::Rgb(red, green, blue) => add(format_args!("{};2;{red};{green};{blue}", first + 8)),
        Color::Palette16(index) | Color::Palette256(index) if index >= 16 => {
            add(format_args!("{};5;{index}", first + 8));
        }
        Color::Palette16(index) | Color::Palette256(index) => {
            let bright = if index & 8 == 0 { 0 } else { 60 };
            add(format_args!("{}", first + bright + (index & 7)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Better than the original, where a terminal that is drawn again shows a bold word plain when a dim one stood before it.
    #[test]
    fn bold_and_dim_come_back_from_every_mix_of_the_two() {
        const SET: u32 = 0x800_0000;
        let mixes = [(false, false), (true, false), (false, true), (true, true)];
        // Another style in each, or no code at all would name the plain one.
        let style = |(bold, dim): (bool, bool)| Style {
            fg: 0x100_0001 | if bold { SET } else { 0 },
            bg: if dim { SET } else { 0 },
            extended: 0,
        };
        for old in mixes {
            for new in mixes {
                let codes = style_codes(style(new), style(old));
                let (mut bold, mut dim) = old;
                for code in codes.split(';').filter(|code| !code.is_empty()) {
                    match code {
                        "1" => bold = true,
                        "2" => dim = true,
                        "22" => (bold, dim) = (false, false),
                        other => panic!("{other} is no code of these two"),
                    }
                }
                assert_eq!((bold, dim), new, "from {old:?} by {codes}");
            }
        }
    }
}
