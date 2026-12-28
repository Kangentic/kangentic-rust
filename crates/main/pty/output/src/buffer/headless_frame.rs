//! A terminal's output as a screen without a window, so that a window that opens later can be given the
//! screen as it is.

use tracing::trace_span;

use super::grid::{Grid, GridLine, Screen};
use super::mode_reset::TerminalCursor;
use super::serialize::serialize;

/// The steps the watchdog names when one holds up a terminal.
pub const HEADLESS_PARSE_SPAN: &str = "pty:headless-parse";
pub const HEADLESS_SERIALIZE_SPAN: &str = "pty:headless-serialize";

/// xterm makes a terminal no smaller than this.
const MIN_COLUMNS: usize = 2;
const MIN_ROWS: usize = 1;

/// The size of a new grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridSize {
    pub columns: usize,
    pub rows: usize,
    /// The most lines kept above the screen.
    pub history: usize,
}

/// A grid that has read everything a terminal wrote.
#[derive(Debug)]
pub struct HeadlessFrame<G> {
    grid: G,
    history: usize,
}

impl<G: Grid> HeadlessFrame<G> {
    /// `history` is `SERIALIZED_SCROLLBACK_LINES` in the original: the most lines a frame carries, and so
    /// the most the grid has to keep.
    pub fn new(
        new_grid: impl FnOnce(GridSize) -> G,
        columns: usize,
        rows: usize,
        history: usize,
    ) -> Self {
        let grid = new_grid(GridSize {
            columns: columns.max(MIN_COLUMNS),
            rows: rows.max(MIN_ROWS),
            history,
        });
        Self { grid, history }
    }

    pub const fn grid(&self) -> &G {
        &self.grid
    }

    /// Reads the text at once. The original reads it a moment later, so there a look at the screen can be a
    /// piece behind.
    pub fn write(&mut self, text: &str) {
        let _span = trace_span!(HEADLESS_PARSE_SPAN).entered();
        self.grid.write(text);
    }

    /// See [`Grid::answer`].
    pub fn answer(&mut self, question: &str) -> Option<String> {
        self.grid.answer(question)
    }

    pub fn resize(&mut self, columns: usize, rows: usize) {
        self.grid
            .resize(columns.max(MIN_COLUMNS), rows.max(MIN_ROWS));
        self.grid.cut_alternate_lines();
    }

    /// The line the cursor is in, counted from the oldest of the history.
    pub fn cursor_row(&self) -> usize {
        let screen = self.grid.active();
        self.grid.base(screen) + self.grid.cursor(screen).row
    }

    /// The first line a peek reads: this many above the screen.
    pub fn peek_floor_row(&self, lookback_rows: usize) -> usize {
        self.grid
            .base(self.grid.active())
            .saturating_sub(lookback_rows)
    }

    /// The text of a line without the empty cells at its end. Empty when there is no such line.
    pub fn line_at(&self, row: usize) -> String {
        let mut text = String::new();
        let Some(line) = self.grid.line(self.grid.active(), row) else {
            return text;
        };
        let last = (0..line.cell_count())
            .rev()
            .find(|column| line.has_text(*column));
        let end = last.map_or(0, |column| column + line.width(column));
        let mut column = 0;
        while column < end.min(line.cell_count()) {
            if line.has_text(column) {
                line.push_text(column, &mut text);
            } else {
                text.push(' ');
            }
            column += line.width(column).max(1);
        }
        text
    }

    /// The lines on the screen.
    pub fn screen_rows(&self) -> Vec<String> {
        let top = self.grid.base(self.grid.active());
        (top..top + self.grid.rows())
            .map(|row| self.line_at(row))
            .collect()
    }

    /// Where a reset puts the cursor back. One that leaves the alternate screen finds it on the other.
    pub fn reset_cursor(&self, leaving_alt_screen: bool) -> TerminalCursor {
        self.grid.cursor(if leaving_alt_screen {
            Screen::Normal
        } else {
            self.grid.active()
        })
    }

    /// The text that draws the terminal as it is now, with up to `history` lines above the screen, or all
    /// that are kept.
    pub fn serialize(&self, history: Option<usize>) -> String {
        let _span = trace_span!(HEADLESS_SERIALIZE_SPAN).entered();
        let history = history.map_or(self.history, |history| history.min(self.history));
        let mut text = serialize(&self.grid, history);
        self.push_scroll_region(&mut text);
        text
    }

    /// The scroll region once more, and the cursor after it, because setting a region moves the cursor.
    fn push_scroll_region(&self, text: &mut String) {
        let (top, bottom) = self.grid.margins();
        let has_region = top > 0 || bottom + 1 < self.grid.rows();
        let is_relative = self.grid.modes().origin;
        if !has_region && !is_relative {
            return;
        }
        if has_region {
            text.push_str(&format!("\x1b[{};{}r", top + 1, bottom + 1));
        }
        let cursor = self.grid.cursor(self.grid.active());
        let above = if is_relative && has_region { top } else { 0 };
        let row = cursor.row.saturating_sub(above) + 1;
        text.push_str(&format!("\x1b[{row};{}H", cursor.col + 1));
    }
}
