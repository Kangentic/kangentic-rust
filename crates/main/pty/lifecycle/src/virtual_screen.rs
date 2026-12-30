//! `virtual-screen.ts`: a small terminal screen, which gives the text a program's drawing adds up to.
//!
//! It is for reading a menu a program drew, not for showing it: colors, scroll regions and saved cursors are
//! left out, and an escape sequence cut in two by the end of a write is dropped.

use kangentic_shared_domain::js;
use kangentic_shared_domain::terminal::wcwidth_v11;

const DEFAULT_COLUMNS: usize = 200;
const DEFAULT_ROWS: usize = 50;

/// One place on the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Cell {
    /// `None` for the right half of a wide character.
    base: Option<char>,
    /// The marks on it, such as an accent.
    marks: String,
}

const BLANK: Cell = Cell {
    base: Some(' '),
    marks: String::new(),
};

/// `VirtualScreen`
#[derive(Debug, Clone)]
pub struct VirtualScreen {
    columns: usize,
    rows: usize,
    grid: Vec<Vec<Cell>>,
    cursor_row: usize,
    cursor_column: usize,
}

impl Default for VirtualScreen {
    fn default() -> Self {
        Self::new(DEFAULT_COLUMNS, DEFAULT_ROWS)
    }
}

impl VirtualScreen {
    /// `new VirtualScreen(cols, rows)`. A screen has at least one cell.
    #[must_use]
    pub fn new(columns: usize, rows: usize) -> Self {
        let (columns, rows) = (columns.max(1), rows.max(1));
        Self {
            columns,
            rows,
            grid: vec![vec![BLANK; columns]; rows],
            cursor_row: 0,
            cursor_column: 0,
        }
    }

    /// `write(data)`
    pub fn write(&mut self, data: &str) {
        let mut rest = data;
        while let Some(character) = rest.chars().next() {
            let after = &rest[character.len_utf8()..];
            rest = match character {
                '\x1b' => self.escape(after),
                _ => {
                    match character {
                        '\r' => self.cursor_column = 0,
                        '\n' => self.line_feed(),
                        '\x08' => self.cursor_column = self.cursor_column.saturating_sub(1),
                        ' '.. => self.put(character),
                        _ => {}
                    }
                    after
                }
            };
        }
    }

    /// `text()`: the rows, each without the space at its end.
    #[must_use]
    pub fn text(&self) -> String {
        let rows = self.grid.iter().map(|row| {
            let mut text = String::with_capacity(row.len());
            for cell in row {
                text.extend(cell.base);
                text.push_str(&cell.marks);
            }
            js::trim_end(&text).to_owned()
        });
        rows.collect::<Vec<_>>().join("\n")
    }

    fn put(&mut self, character: char) {
        let width = usize::from(wcwidth_v11(character));
        if width == 0 {
            if character >= '\u{A0}' {
                self.put_mark(character);
            }
            return;
        }
        if self.cursor_column + width > self.columns {
            self.cursor_column = 0;
            self.line_feed();
        }
        let row = &mut self.grid[self.cursor_row];
        row[self.cursor_column] = Cell {
            base: Some(character),
            marks: String::new(),
        };
        if width == 2
            && let Some(covered) = row.get_mut(self.cursor_column + 1)
        {
            *covered = Cell {
                base: None,
                marks: String::new(),
            };
        }
        self.cursor_column += width;
    }

    /// Puts an accent on the character before the cursor.
    fn put_mark(&mut self, mark: char) {
        let row = &mut self.grid[self.cursor_row];
        let Some(mut column) = self.cursor_column.checked_sub(1) else {
            return;
        };
        let covered = |cell: &Cell| cell.base.is_none() && cell.marks.is_empty();
        if row.get(column).is_some_and(covered) {
            let Some(left) = column.checked_sub(1) else {
                return;
            };
            column = left;
        }
        if let Some(cell) = row.get_mut(column) {
            cell.marks.push(mark);
        }
    }

    fn line_feed(&mut self) {
        if self.cursor_row + 1 < self.rows {
            self.cursor_row += 1;
            return;
        }
        self.grid.rotate_left(1);
        self.grid[self.cursor_row].fill(BLANK);
    }

    fn erase_in_line(&mut self, mode: f64) {
        let row = &mut self.grid[self.cursor_row];
        let cursor = self.cursor_column.min(row.len());
        let erased = if mode == 1.0 {
            let end = (cursor + 1).min(row.len());
            &mut row[..end]
        } else if mode == 2.0 {
            &mut row[..]
        } else {
            &mut row[cursor..]
        };
        erased.fill(BLANK);
    }

    fn erase_in_display(&mut self, mode: f64) {
        let whole_rows = if mode == 1.0 {
            self.erase_in_line(1.0);
            0..self.cursor_row
        } else if mode == 2.0 || mode == 3.0 {
            0..self.rows
        } else {
            self.erase_in_line(0.0);
            self.cursor_row + 1..self.rows
        };
        for row in &mut self.grid[whole_rows] {
            row.fill(BLANK);
        }
    }

    /// Takes the escape sequence whose text after the escape this is, and returns what follows it.
    fn escape<'a>(&mut self, text: &'a str) -> &'a str {
        let mut characters = text.chars();
        match characters.next() {
            None => "",
            Some('[') => {
                let inside = characters.as_str();
                let Some(end) = inside.find(|character| ('@'..='~').contains(&character)) else {
                    return "";
                };
                let parameters = &inside[..end];
                let parameters = parameters
                    .strip_prefix(['?', '<', '>', '=', '!'])
                    .unwrap_or(parameters);
                self.control(parameters, inside.as_bytes()[end]);
                &inside[end + 1..]
            }
            Some(']') => {
                let inside = characters.as_str();
                let bell = inside.find('\x07').map(|at| (at, 1));
                let terminator = inside.find("\x1b\\").map(|at| (at, 2));
                let end = bell.into_iter().chain(terminator).min();
                end.map_or("", |(at, length)| &inside[at + length..])
            }
            Some('(' | ')' | '#') => self.after_one_unit(characters.as_str()),
            Some(_) => self.after_one_unit(text),
        }
    }

    /// Skips one UTF-16 unit. The original draws the half of a character that leaves as a broken one.
    fn after_one_unit<'a>(&mut self, text: &'a str) -> &'a str {
        let mut characters = text.chars();
        if characters
            .next()
            .is_some_and(|skipped| skipped.len_utf16() == 2)
        {
            self.put(char::REPLACEMENT_CHARACTER);
        }
        characters.as_str()
    }

    fn control(&mut self, parameters: &str, last: u8) {
        let number = |text: &str| js::parse_int(text).filter(|number| number.is_finite());
        let mut numbers = parameters.split(';').map(number);
        let first = numbers.next().flatten();
        let second = numbers.next().flatten();
        let count = first.filter(|first| *first > 0.0).unwrap_or(1.0);
        let place = |number: Option<f64>| number.unwrap_or(1.0) - 1.0;
        // A screen is far smaller than what an f64 counts exactly.
        #[expect(
            clippy::cast_precision_loss,
            reason = "a row and a column are small numbers"
        )]
        let (row, column) = (self.cursor_row as f64, self.cursor_column as f64);
        match last {
            b'H' | b'f' => {
                self.cursor_row = clamp(place(first), self.rows);
                self.cursor_column = clamp(place(second), self.columns);
            }
            b'A' => self.cursor_row = clamp(row - count, self.rows),
            b'B' => self.cursor_row = clamp(row + count, self.rows),
            b'C' => self.cursor_column = clamp(column + count, self.columns),
            b'D' => self.cursor_column = clamp(column - count, self.columns),
            b'G' => self.cursor_column = clamp(place(first), self.columns),
            b'd' => self.cursor_row = clamp(place(first), self.rows),
            b'J' => self.erase_in_display(first.unwrap_or(0.0)),
            b'K' => self.erase_in_line(first.unwrap_or(0.0)),
            b'X' => {
                let end = clamp(column + count, self.columns + 1);
                let start = self.cursor_column.min(end);
                self.grid[self.cursor_row][start..end].fill(BLANK);
            }
            _ => {}
        }
    }
}

/// The number as an index into a list of that length.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a cast of a float stops at the ends of the integer's range"
)]
fn clamp(number: f64, length: usize) -> usize {
    (number as usize).min(length - 1)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn draws_as_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "virtual-screen") {
            let mut screen = VirtualScreen::new(case.argument(0), case.argument(1));
            for data in case.argument::<Vec<String>>(2) {
                screen.write(&data);
            }
            case.assert_returns(&screen.text());
        }
    }

    proptest! {
        #[test]
        fn takes_any_output(
            columns in 0_usize..6,
            rows in 0_usize..4,
            writes in proptest::collection::vec(
                "([a日\u{301}\u{1F600}\r\n\u{8}]|\u{1b}\\[[?]?[0-9]{0,2};?[0-9]{0,2}[A-DGHJKXdfm]|\u{1b}.){0,20}",
                0..5,
            ),
        ) {
            let mut screen = VirtualScreen::new(columns, rows);
            for data in &writes {
                screen.write(data);
            }
            prop_assert_eq!(screen.text().split('\n').count(), rows.max(1));
        }
    }
}

#[cfg(test)]
mod default_tests {
    use super::VirtualScreen;

    /// The original's screen is 200 columns by 50 rows when nobody says otherwise.
    #[test]
    fn a_screen_of_no_given_size_has_the_size_of_the_original() {
        let mut screen = VirtualScreen::default();
        screen.write(&"a".repeat(201));
        let text = screen.text();
        let lines: Vec<&str> = text.split('\n').collect();
        assert_eq!(lines.len(), 50);
        assert_eq!(lines[0].trim_end().len(), 200);
        assert_eq!(lines[1].trim_end(), "a");
    }
}
