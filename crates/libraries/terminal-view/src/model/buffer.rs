//! One screen: its lines, the history above them, the cursor and the margins.
//!
//! Follows `common/buffer/Buffer.ts` of xterm.js.
//! Copyright (c) 2017 The xterm.js authors. MIT License.

use std::collections::{BTreeSet, VecDeque};
use std::mem;

use super::line::{Attributes, Line};
use super::reflow;

const TAB_WIDTH: usize = 8;

/// Rows and columns are signed, because xterm lets a saved row go below zero in a reflow.
#[derive(Clone, Debug)]
pub struct Buffer {
    pub lines: VecDeque<Line>,
    /// The line at the top of the view.
    pub display_top: i32,
    /// The line at the top of the screen. Everything above it is history.
    pub base: i32,
    pub x: i32,
    pub y: i32,
    pub scroll_top: i32,
    pub scroll_bottom: i32,
    pub saved_x: i32,
    pub saved_y: i32,
    /// Lines dropped from the top since the start, so a reader can keep its place.
    pub trimmed: u64,
    tabs: BTreeSet<usize>,
    columns: usize,
    rows: usize,
    /// None for the second screen, which has no history and never reflows.
    scrollback: Option<usize>,
    max_len: usize,
    /// Where xterm's ring of lines would start. Only `reflow_narrower` needs it, for a bug there.
    ring_start: usize,
}

const fn signed(value: usize) -> i32 {
    // Lines and columns stay far below this limit.
    value as i32
}

impl Buffer {
    #[must_use]
    pub fn new(columns: usize, rows: usize, scrollback: Option<usize>) -> Self {
        let mut buffer = Self {
            lines: VecDeque::new(),
            display_top: 0,
            base: 0,
            x: 0,
            y: 0,
            scroll_top: 0,
            scroll_bottom: signed(rows) - 1,
            saved_x: 0,
            saved_y: 0,
            trimmed: 0,
            tabs: BTreeSet::new(),
            columns,
            rows,
            scrollback,
            max_len: rows + scrollback.unwrap_or(0),
            ring_start: 0,
        };
        buffer.reset_tabs();
        buffer
    }

    /// Where a row of the screen is in `lines`. The second screen can end up with rows past its last
    /// line, when it was made smaller while a program was not using it. xterm's ring starts over there.
    fn index_of(&self, row: i32) -> Option<usize> {
        usize::try_from(self.base + row)
            .ok()?
            .checked_rem(self.max_len)
    }

    /// The most lines there can be, the history included.
    #[must_use]
    pub const fn max_len(&self) -> usize {
        self.max_len
    }

    /// Whether lines above the screen can be scrolled to.
    #[must_use]
    pub const fn has_scrollback(&self) -> bool {
        self.scrollback.is_some() && self.max_len > self.rows
    }

    /// The line at an index from the top of the history. xterm's ring of lines starts over at both ends,
    /// though above the first line only as far as the ring's own first slot.
    #[must_use]
    pub fn line_at(&self, index: i32) -> Option<&Line> {
        if !self.has_slot(index) {
            return None;
        }
        self.lines
            .get(index.rem_euclid(signed(self.max_len)) as usize)
    }

    /// Whether xterm's ring has a slot for the index. Where it has one and there is no line, xterm still
    /// finds a line it dropped.
    #[must_use]
    pub const fn has_slot(&self, index: i32) -> bool {
        self.max_len > 0 && signed(self.ring_start % self.max_len) + index >= 0
    }

    /// Whether the cursor's line is in view.
    #[must_use]
    pub const fn is_cursor_in_view(&self) -> bool {
        let row = self.base + self.y - self.display_top;
        row >= 0 && row < signed(self.rows)
    }

    #[must_use]
    pub fn line(&self, row: i32) -> Option<&Line> {
        self.lines.get(self.index_of(row)?)
    }

    pub fn line_mut(&mut self, row: i32) -> Option<&mut Line> {
        let index = self.index_of(row)?;
        self.lines.get_mut(index)
    }

    pub fn set_wrapped(&mut self, row: i32, value: bool) {
        if let Some(line) = self.line_mut(row) {
            line.is_wrapped = value;
        }
    }

    /// Gives a buffer without any line its first ones.
    pub fn fill_viewport(&mut self, attributes: &Attributes) {
        let columns = self.columns;
        self.lines
            .resize_with(self.rows, || Line::new(columns, attributes, false));
    }

    pub fn clear(&mut self) {
        self.display_top = 0;
        self.base = 0;
        self.x = 0;
        self.y = 0;
        self.lines.clear();
        self.max_len = self.rows + self.scrollback.unwrap_or(0);
        self.ring_start = 0;
        self.scroll_top = 0;
        self.scroll_bottom = signed(self.rows) - 1;
        self.reset_tabs();
    }

    /// Drops lines from the top. The caller moves `base` and `display_top`.
    pub fn trim_start(&mut self, count: usize) {
        let count = count.min(self.lines.len());
        self.lines.drain(..count);
        self.trimmed += count as u64;
        self.ring_start += count;
    }

    /// Adds a line under the row `bottom`. A full buffer uses the memory of its oldest line for it.
    /// Returns whether the oldest line was dropped.
    pub fn push_under(&mut self, bottom: usize, attributes: &Attributes, is_wrapped: bool) -> bool {
        let is_last = bottom + 1 == self.lines.len();
        if self.lines.len() < self.max_len {
            self.lines.insert(
                (bottom + 1).min(self.lines.len()),
                Line::new(self.columns, attributes, is_wrapped),
            );
            return false;
        }
        // It is full, so it has one.
        let line = self.lines.pop_front();
        let mut line = line.unwrap_or_else(|| Line::new(0, attributes, false));
        line.recycle(self.columns, attributes, is_wrapped);
        self.lines.insert(bottom.min(self.lines.len()), line);
        self.trimmed += 1;
        self.ring_start += 1;
        if is_last {
            self.ring_start %= self.max_len;
        }
        true
    }

    /// Adds a blank line at the end. A full buffer drops its oldest line, and as in xterm nothing else
    /// moves with it.
    fn push_blank(&mut self, columns: usize) {
        if self.lines.len() >= self.max_len {
            self.trim_start(1);
            self.ring_start %= self.max_len;
        }
        self.lines
            .push_back(Line::new(columns, &Attributes::default(), false));
    }

    fn set_max_len(&mut self, max_len: usize) {
        if self.max_len != max_len {
            self.max_len = max_len;
            self.ring_start = 0;
        }
    }

    /// Changes how much history is kept, and drops what no longer fits at once. The second screen keeps
    /// none, but as in xterm this counts as a resize for it too.
    pub fn set_scrollback(&mut self, scrollback: usize) {
        if self.scrollback.is_some() {
            self.scrollback = Some(scrollback);
        }
        self.resize(self.columns, self.rows);
        self.extend_tabs(self.columns);
    }

    pub fn resize(&mut self, columns: usize, rows: usize) {
        let blank = Attributes::default();
        let new_max = rows + self.scrollback.unwrap_or(0);
        self.set_max_len(self.max_len.max(new_max));

        if !self.lines.is_empty() {
            if self.columns < columns {
                self.lines
                    .iter_mut()
                    .for_each(|line| line.resize(columns, &blank));
            }
            let added = self.resize_rows(columns, rows);
            if new_max < self.max_len {
                let excess = self.lines.len().saturating_sub(new_max);
                if excess > 0 {
                    self.trim_start(excess);
                    self.base = (self.base - signed(excess)).max(0);
                    self.display_top = (self.display_top - signed(excess)).max(0);
                    self.saved_y = (self.saved_y - signed(excess)).max(0);
                }
                self.set_max_len(new_max);
            }
            self.x = self.x.min(signed(columns) - 1);
            self.y = self.y.min(signed(rows) - 1) + added;
            self.saved_x = self.saved_x.min(signed(columns) - 1);
            self.scroll_top = 0;
        }
        self.scroll_bottom = signed(rows) - 1;

        if self.scrollback.is_some() {
            if columns > self.columns {
                self.reflow_wider(columns, rows);
            } else if columns < self.columns {
                self.reflow_narrower(columns, rows);
                self.lines
                    .iter_mut()
                    .for_each(|line| line.resize(columns, &blank));
            }
        }
        self.columns = columns;
        self.rows = rows;
        if !self.lines.is_empty() {
            self.y = self
                .y
                .min((signed(self.lines.len()) - self.base - 1).max(0));
        }
    }

    /// Adds or removes rows. Returns how far the cursor moves down for lines taken back from history.
    fn resize_rows(&mut self, columns: usize, rows: usize) -> i32 {
        let mut added = 0;
        for _ in self.rows..rows {
            // There is never more than the old rows and the history, and each turn adds one row.
            debug_assert!(signed(self.lines.len()) < signed(rows) + self.base);
            if self.base > 0 && signed(self.lines.len()) <= self.base + self.y + added + 1 {
                self.base -= 1;
                added += 1;
                self.display_top = (self.display_top - 1).max(0);
            } else {
                self.push_blank(columns);
            }
        }
        for _ in rows..self.rows {
            if signed(self.lines.len()) <= signed(rows) + self.base {
                continue;
            }
            if signed(self.lines.len()) > self.base + self.y + 1 {
                self.lines.pop_back();
            } else {
                self.base += 1;
                self.display_top += 1;
            }
        }
        added
    }

    /// Whether a group of lines holds the cursor. The program redraws those itself, so they stay.
    fn holds_cursor(&self, start: usize, count: usize) -> bool {
        let cursor = self.base + self.y;
        cursor >= signed(start) && cursor < signed(start + count)
    }

    fn reflow_wider(&mut self, columns: usize, rows: usize) {
        let mut lines: Vec<Line> = mem::take(&mut self.lines).into();
        let mut removed = vec![false; lines.len()];
        let mut start = 0;
        while start + 1 < lines.len() {
            let count = 1 + lines[start + 1..]
                .iter()
                .take_while(|line| line.is_wrapped)
                .count();
            if count > 1 && !self.holds_cursor(start, count) {
                let empty =
                    reflow::widen_group(&mut lines[start..start + count], self.columns, columns);
                removed[start + count - empty..start + count].fill(true);
            }
            start += count;
        }
        let total = removed.iter().filter(|gone| **gone).count();
        self.lines = lines
            .into_iter()
            .zip(removed)
            .filter(|(_, gone)| !gone)
            .map(|(line, _)| line)
            .collect();
        if total == 0 {
            return;
        }
        for _ in 0..total {
            if self.base == 0 {
                self.y = (self.y - 1).max(0);
                if self.lines.len() < rows {
                    self.push_blank(columns);
                }
            } else {
                if self.display_top == self.base {
                    self.display_top -= 1;
                }
                self.base -= 1;
            }
        }
        self.saved_y = (self.saved_y - signed(total)).max(0);
    }

    fn reflow_narrower(&mut self, columns: usize, rows: usize) {
        // Each entry: the index the new lines go before, and the lines. Found from the bottom up.
        let mut inserts: Vec<(usize, Vec<Line>)> = Vec::new();
        let mut insert_count = 0;
        // xterm takes a line off the end by lowering the count, and goes on to break up the lines it took
        // off. So they stay in `lines` until the loop is over.
        let mut kept = self.lines.len();
        let mut index = kept;
        while index > 0 {
            index -= 1;
            let line = &self.lines[index];
            if !line.is_wrapped && line.trimmed_len() <= columns {
                continue;
            }
            let end = index + 1;
            while index > 0 && self.lines[index].is_wrapped {
                index -= 1;
            }
            if self.holds_cursor(index, end - index) {
                continue;
            }
            let mut group: Vec<Line> = self
                .lines
                .range_mut(index..end)
                .map(|line| mem::replace(line, Line::new(0, &Attributes::default(), false)))
                .collect();
            let old_count = group.len();
            let (lengths, new_lines) = self.narrow_group(&mut group, columns);
            let change = signed(lengths) - signed(old_count);
            let trimmed = if self.base == 0 && self.y != signed(kept) - 1 {
                (self.y - signed(self.max_len) + change).max(0)
            } else {
                (signed(kept) - signed(self.max_len) + change).max(0)
            };
            for (slot, line) in self.lines.range_mut(index..end).zip(group) {
                *slot = line;
            }
            if !new_lines.is_empty() {
                insert_count += new_lines.len();
                inserts.push((end, new_lines));
            }
            for _ in 0..(change - trimmed).max(0) {
                if self.base == 0 {
                    if self.y < signed(rows) - 1 {
                        self.y += 1;
                        kept -= 1;
                    } else {
                        self.base += 1;
                        self.display_top += 1;
                    }
                } else if self.base < signed(self.max_len.min(kept + insert_count)) - signed(rows) {
                    if self.base == self.display_top {
                        self.display_top += 1;
                    }
                    self.base += 1;
                }
            }
            self.saved_y = (self.saved_y + change).min(self.base + signed(rows) - 1);
        }
        self.lines.truncate(kept);
        if inserts.is_empty() {
            return;
        }
        let mut lines = VecDeque::with_capacity(self.lines.len() + insert_count);
        let mut old = mem::take(&mut self.lines).into_iter();
        let excess = (old.len() + insert_count).saturating_sub(self.max_len);
        let mut cut_from = excess;
        let mut taken = 0;
        while let Some((before, new_lines)) = inserts.pop() {
            let before = before.min(kept);
            lines.extend(old.by_ref().take(before - taken));
            taken = before;
            if (lines.len()..lines.len() + new_lines.len()).contains(&excess) {
                cut_from = lines.len();
            }
            lines.extend(new_lines);
        }
        lines.extend(old);
        // xterm's bug, kept: when the cut goes through a group's new lines, it writes the ones above the
        // cut over the last rows of the screen, because its ring takes a row of -1 for the last one.
        // A row the ring cannot place is lost, except on its first slot: JavaScript's -0 is index 0.
        for above in 1..=excess - cut_from {
            if above <= self.ring_start || (above - self.ring_start).is_multiple_of(self.max_len) {
                let place = excess + (self.max_len - above % self.max_len) % self.max_len;
                lines.swap(excess - above, place);
            }
        }
        self.lines = lines;
        // The ring stays where it was, because the lines above the cut never entered it.
        let ring_start = self.ring_start;
        self.trim_start(excess);
        self.ring_start = ring_start;
    }

    /// Breaks a wrapped group into narrower lines. Returns how many lines the text takes, and the lines
    /// that did not exist before.
    fn narrow_group(&self, group: &mut Vec<Line>, columns: usize) -> (usize, Vec<Line>) {
        let blank = Attributes::default();
        let old_count = group.len();
        let lengths = reflow::narrow_lengths(group, self.columns, columns);
        let last_len = group.last().map_or(0, Line::trimmed_len);
        group.extend((old_count..lengths.len()).map(|_| Line::new(self.columns, &blank, true)));

        let mut target = lengths.len();
        let mut target_column = 0;
        let mut source = old_count;
        let mut source_column = last_len;
        // Backwards, so nothing is overwritten before it is copied.
        while source > 0 {
            if target_column == 0 {
                if target == 0 {
                    break;
                }
                target -= 1;
                target_column = lengths[target];
            }
            let count = source_column.min(target_column);
            source_column -= count;
            target_column -= count;
            reflow::copy_cells(
                group,
                (source - 1, source_column),
                (target, target_column),
                count,
                true,
            );
            if source_column == 0 {
                source -= 1;
                source_column = reflow::wrapped_len(group, source.saturating_sub(1), self.columns);
            }
        }
        for (line, length) in group.iter_mut().zip(&lengths) {
            if *length < columns {
                line.set_blank(*length, &blank);
            }
        }
        (lengths.len(), group.split_off(old_count))
    }

    fn reset_tabs(&mut self) {
        self.tabs = (0..self.columns).step_by(TAB_WIDTH).collect();
    }

    /// Adds the stops a wider screen needs, from the last one there is.
    pub fn extend_tabs(&mut self, from: usize) {
        let start = if self.tabs.contains(&from) {
            from
        } else {
            self.previous_stop(signed(from)) as usize
        };
        self.tabs.extend((start..self.columns).step_by(TAB_WIDTH));
    }

    pub fn set_tab(&mut self) {
        self.tabs.extend(usize::try_from(self.x));
    }

    pub fn clear_tab(&mut self) {
        if let Ok(column) = usize::try_from(self.x) {
            self.tabs.remove(&column);
        }
    }

    pub fn clear_tabs(&mut self) {
        self.tabs.clear();
    }

    #[must_use]
    pub fn previous_stop(&self, x: i32) -> i32 {
        let stop = usize::try_from(x)
            .ok()
            .and_then(|x| self.tabs.range(..x).next_back());
        stop.map_or(0, |stop| signed(*stop))
            .min(signed(self.columns) - 1)
    }

    #[must_use]
    pub fn next_stop(&self, x: i32) -> i32 {
        let stop = usize::try_from(x + 1)
            .ok()
            .and_then(|x| self.tabs.range(x..).next());
        stop.map_or(signed(self.columns), |stop| signed(*stop))
            .min(signed(self.columns) - 1)
    }
}
