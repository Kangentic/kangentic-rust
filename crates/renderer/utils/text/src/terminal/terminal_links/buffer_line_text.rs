//! Reads a terminal row and the rows that continue it as one text, and maps a place in it back to its cell.
//!
//! A place in the text is not a column: a wide glyph takes two cells, and an emoji two UTF-16 units. So the
//! map is built cell by cell, from the widths the terminal itself gave.
//!
//! Two things continue a row. A soft wrap is `is_wrapped`. The wrap an agent draws itself is not, and a URL
//! split across such rows would open cut short, so [`continues_on_next_row`] reads that off the screen.

use serde::{Deserialize, Serialize};

/// One cell of a terminal's row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalCell {
    /// The character with its combining marks. Empty for a cell nothing was written to.
    pub text: String,
    /// In cells, by Unicode 11. The second cell of a wide glyph has width 0.
    pub width: u32,
}

/// One row of a terminal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalLine {
    /// Whether the terminal itself wrapped the row before onto this one.
    pub is_wrapped: bool,
    pub cells: Vec<TerminalCell>,
}

/// What the link helpers read of a terminal: the buffer that shows now, which an agent can switch.
pub trait TerminalBuffer {
    fn columns(&self) -> u32;
    /// A row by its place in the buffer, scrollback included, from 0.
    fn line(&self, row: u32) -> Option<TerminalLine>;
}

/// The cell a UTF-16 unit of a [`LogicalLine`] came from. Row and column count from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct CellOrigin {
    pub row: u32,
    pub column: u32,
    pub width: u32,
}

/// A row and the rows that continue it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogicalLine {
    pub text: String,
    /// One for each UTF-16 unit of `text`.
    pub cell_of: Vec<CellOrigin>,
}

/// A cell of the terminal, counted from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellPoint {
    pub x: u32,
    pub y: u32,
}

/// The cells from `start` to `end`, both of them included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellRange {
    pub start: CellPoint,
    pub end: CellPoint,
}

impl CellRange {
    /// The first and last column of a row of the range. A row in the middle is covered whole.
    #[must_use]
    pub const fn columns_on(&self, row: u32, columns: u32) -> (u32, u32) {
        let first = if row == self.start.y { self.start.x } else { 1 };
        let last = if row == self.end.y {
            self.end.x
        } else {
            columns
        };
        (first, last)
    }

    pub(crate) const fn touches_row(&self, row: u32) -> bool {
        self.start.y <= row && row <= self.end.y
    }
}

/// How far a logical line reaches each way. An agent can draw a whole screen that reads as one wrapped line.
const MAX_WRAPPED_ROWS_EACH_WAY: u32 = 4;
/// How far short of the edge an agent's own text column can stop. Wide, so [`continues_on_next_row`] also
/// asks that the word below did not fit in the gap.
const WRAP_MARGIN_CELLS: i64 = 12;
/// The indent an agent puts on a wrapped row. A deeper one is another block of text.
const MAX_CONTINUATION_INDENT: u32 = 8;

const fn is_link_character(character: char) -> bool {
    character.is_ascii_alphanumeric()
        || matches!(
            character,
            '-' | '.'
                | '_'
                | '~'
                | ':'
                | '/'
                | '\\'
                | '?'
                | '#'
                | '['
                | ']'
                | '@'
                | '!'
                | '$'
                | '&'
                | '\''
                | '('
                | ')'
                | '*'
                | '+'
                | ','
                | ';'
                | '='
                | '%'
        )
}

/// A cell something can be in: not the second half of a wide glyph.
struct RowCell {
    text: String,
    column: u32,
    width: u32,
}

impl RowCell {
    /// Blank, or a line drawn around the text, which is never part of a link.
    fn is_frame(&self) -> bool {
        self.text == " " || self.is_box_drawing()
    }

    fn is_box_drawing(&self) -> bool {
        let mut characters = self.text.chars();
        matches!(
            (characters.next(), characters.next()),
            (Some('\u{2500}'..='\u{257f}'), None)
        )
    }
}

fn read_row(line: TerminalLine) -> Vec<RowCell> {
    let cells = (0_u32..)
        .zip(line.cells)
        .filter(|(_, cell)| cell.width != 0);
    let read = |(column, cell): (u32, TerminalCell)| RowCell {
        text: if cell.text.is_empty() {
            " ".to_owned()
        } else {
            cell.text
        },
        column,
        width: cell.width,
    };
    cells.map(read).collect()
}

fn first_ink(cells: &[RowCell]) -> Option<usize> {
    cells.iter().position(|cell| !cell.is_frame())
}

fn last_ink(cells: &[RowCell]) -> Option<usize> {
    cells.iter().rposition(|cell| !cell.is_frame())
}

/// Where a row's text area ends: the terminal's edge, or a border drawn at the right of it.
fn text_area_end(cells: &[RowCell], columns: u32) -> u32 {
    match cells.iter().rfind(|cell| cell.text != " ") {
        Some(cell) if cell.is_frame() => cell.column,
        _ => columns,
    }
}

/// Whether an agent wrapped a link from this row onto the next.
///
/// The row runs close to its edge, its last word has a path separator, and the next row opens, at a small
/// indent, with a word that did not fit in the gap. That last test tells a word broken in the middle from a
/// line that ends in a URL.
fn continues_on_next_row(buffer: &dyn TerminalBuffer, row: u32, rows_back: u32) -> bool {
    let Some(line) = buffer.line(row) else {
        return false;
    };
    let next_line = buffer.line(row + 1).filter(|line| !line.is_wrapped);
    let Some(next_line) = next_line else {
        return false;
    };

    let cells = read_row(line);
    let Some(last) = last_ink(&cells) else {
        return false;
    };
    let gap = i64::from(text_area_end(&cells, buffer.columns()))
        - i64::from(cells[last].column + cells[last].width);
    if gap > WRAP_MARGIN_CELLS {
        return false;
    }
    let before_word = cells[..last].iter().rposition(RowCell::is_frame);
    let word_start = before_word.map_or(0, |frame| frame + 1);
    let is_separator = |cell: &RowCell| cell.text == "/" || cell.text == "\\";
    if !cells[word_start..=last].iter().any(is_separator) {
        // A middle row of a long URL may hold no separator. It counts when the whole row is that one word,
        // carried on from the row above.
        let is_whole_row_of_a_link = Some(word_start) == first_ink(&cells)
            && row > 0
            && rows_back < MAX_WRAPPED_ROWS_EACH_WAY
            && continues_on_next_row(buffer, row - 1, rows_back + 1);
        if !is_whole_row_of_a_link {
            return false;
        }
    }

    let next_cells = read_row(next_line);
    let Some(first) = first_ink(&next_cells) else {
        return false;
    };
    if next_cells[first].column > MAX_CONTINUATION_INDENT
        || !next_cells[first].text.chars().any(is_link_character)
    {
        return false;
    }
    let next_word = next_cells[first..]
        .iter()
        .take_while(|cell| !cell.is_frame());
    i64::try_from(next_word.count()).is_ok_and(|length| length > gap)
}

/// Reads the row at `row`, counted from 0, with the rows around it that belong to it.
#[must_use]
pub fn read_logical_line(buffer: &dyn TerminalBuffer, row: u32) -> LogicalLine {
    let is_wrapped = |row: u32| buffer.line(row).is_some_and(|line| line.is_wrapped);
    let joins_next = |row: u32| is_wrapped(row + 1) || continues_on_next_row(buffer, row, 0);

    let mut first_row = row;
    while row - first_row < MAX_WRAPPED_ROWS_EACH_WAY && first_row > 0 && joins_next(first_row - 1)
    {
        first_row -= 1;
    }
    let mut last_row = row;
    while last_row - row < MAX_WRAPPED_ROWS_EACH_WAY && joins_next(last_row) {
        last_row += 1;
    }

    let mut text = String::new();
    let mut cell_of = Vec::new();
    for current_row in first_row..=last_row {
        let Some(line) = buffer.line(current_row) else {
            continue;
        };
        // An agent's own wrap keeps neither the padding at the end of a row nor the indent at the start of
        // the next. A soft wrap has neither.
        let from_drawn_wrap = current_row > first_row && !line.is_wrapped;
        let into_drawn_wrap = current_row < last_row && !is_wrapped(current_row + 1);
        let cells = read_row(line);
        let start = if from_drawn_wrap {
            first_ink(&cells).unwrap_or(0)
        } else {
            0
        };
        let end = if into_drawn_wrap {
            last_ink(&cells).map_or(0, |last| last + 1)
        } else {
            cells.len()
        };
        for cell in cells.get(start..end).unwrap_or_default() {
            text.push_str(&cell.text);
            let origin = CellOrigin {
                row: current_row,
                column: cell.column,
                width: cell.width,
            };
            cell_of.extend(cell.text.encode_utf16().map(|_| origin));
        }
    }
    LogicalLine { text, cell_of }
}

/// The cells of a part of the text, given in UTF-16 units, or `None` for a part outside it.
#[must_use]
pub fn cell_range_of(line: &LogicalLine, start: usize, end: usize) -> Option<CellRange> {
    let first = line.cell_of.get(start)?;
    let last = line.cell_of.get(end.checked_sub(1)?)?;
    Some(CellRange {
        start: CellPoint {
            x: first.column + 1,
            y: first.row + 1,
        },
        // The column counts from 0 and x from 1, so this is the last cell a wide glyph covers.
        end: CellPoint {
            x: last.column + last.width,
            y: last.row + 1,
        },
    })
}

/// What the cells of a range show, row by row. It is the text of a link whose address is something else.
#[must_use]
pub fn read_range_text(buffer: &dyn TerminalBuffer, range: &CellRange) -> String {
    let mut text = String::new();
    for row in range.start.y..=range.end.y {
        let Some(line) = row.checked_sub(1).and_then(|row| buffer.line(row)) else {
            continue;
        };
        let (first, last) = range.columns_on(row, buffer.columns());
        let shown = (1_u32..).zip(&line.cells);
        let shown = shown.filter(|(column, _)| (first..=last).contains(column));
        text.extend(shown.map(|(_, cell)| cell.text.as_str()));
    }
    text
}
