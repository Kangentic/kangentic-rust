//! Finding text in the terminal. A search is plain text and does not tell capitals from small letters,
//! which is the only kind the app runs.
//!
//! Follows `SearchEngine.ts`, `SearchLineCache.ts` and `DecorationManager.ts` of xterm.js's search addon.
//! Copyright (c) 2017 The xterm.js authors. MIT License.

use std::collections::HashMap;
use std::rc::Rc;
use std::{mem, ops};

use crate::model::Content;
use crate::select::{Point, Range};

/// Text that was found: where it starts, and how many cells it takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Match {
    pub at: Point,
    pub length: i32,
}

/// Cells of one line to color because of a match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub line: i32,
    pub column: i32,
    pub width: i32,
    /// The match the search is on now.
    pub is_active: bool,
    /// Left behind by an earlier search, as in xterm. It has no edge.
    pub is_stale: bool,
}

impl Match {
    /// The cells of a match, a piece for each line it is on.
    pub(crate) fn marks(self, columns: i32, is_active: bool) -> impl Iterator<Item = Mark> {
        let (mut line, mut column, mut rest) = (self.at.y, self.at.x, self.length);
        std::iter::from_fn(move || {
            if rest <= 0 || column >= columns {
                return None;
            }
            let width = (columns - column).min(rest);
            let mark = Mark {
                line,
                column,
                width,
                is_active,
                is_stale: false,
            };
            (line, column, rest) = (line + 1, 0, rest - width);
            Some(mark)
        })
    }
}

/// A line and the ones that continue it, as one text, and where each of them starts in it.
#[derive(Debug)]
struct Joined {
    small: Vec<u16>,
    starts: Vec<usize>,
}

/// The lines already read. As in xterm they are read again only after a new line, a cursor that moved
/// or a resize, so text that changed without any of those is searched as it was.
#[derive(Debug, Default)]
pub(crate) struct ReadLines(HashMap<i32, Rc<Joined>>);

impl ReadLines {
    pub(crate) fn forget(&mut self) {
        self.0.clear();
    }

    fn get(&mut self, content: &Content, row: i32) -> Rc<Joined> {
        Rc::clone(
            self.0
                .entry(row)
                .or_insert_with(|| Rc::new(join_lines(content, row))),
        )
    }
}

fn join_lines(content: &Content, first: i32) -> Joined {
    let buffer = content.buffer();
    let mut text = String::new();
    let mut starts = vec![0];
    let mut length = 0;
    // A buffer whose every line continues the one above has no end to stop at.
    for row in first..first + buffer.lines.len() as i32 + 1 {
        let Some(line) = buffer.line_at(row) else {
            break;
        };
        let next = buffer.line_at(row + 1).filter(|next| next.is_wrapped);
        let mut part = line.text(next.is_none(), 0, None);
        if let Some(next) = next {
            let last = line.len().saturating_sub(1);
            // A wide character that did not fit left the last cell empty.
            if !line.has_content(last) && line.width(last) == 1 && next.width(0) == 2 {
                part.pop();
            }
        }
        text.push_str(&part);
        if next.is_none() {
            break;
        }
        length += part.encode_utf16().count();
        starts.push(length);
    }
    Joined {
        small: text.to_lowercase().encode_utf16().collect(),
        starts,
    }
}

/// How many cells the first `offset` characters of a line take.
fn columns_of(content: &Content, row: i32, mut offset: i32) -> i32 {
    let Some(line) = content.buffer().line_at(row) else {
        return 0;
    };
    let mut column = 0;
    while column < offset && (column as usize) < line.len() {
        let units = line.units(column as usize) as i32;
        if units > 1 {
            offset -= units - 1;
        }
        let next = column as usize + 1;
        if next < line.len() && line.width(next) == 0 {
            offset += 1;
        }
        column += 1;
    }
    offset
}

/// How many characters come before a column, counted over the lines that continue the first.
fn characters_before(content: &Content, mut row: i32, mut columns: i32) -> usize {
    let buffer = content.buffer();
    let mut count = 0;
    let mut line = buffer.line_at(row);
    while let Some(at) = line.filter(|_| columns > 0) {
        for column in 0..(columns.min(content.columns() as i32) as usize).min(at.len()) {
            if at.width(column) != 0 {
                count += at.units(column).max(1);
            }
        }
        row += 1;
        line = buffer.line_at(row).filter(|line| line.is_wrapped);
        columns -= content.columns() as i32;
    }
    count
}

pub(crate) struct Search<'a> {
    content: &'a Content,
    lines: &'a mut ReadLines,
    small: Vec<u16>,
    length: usize,
}

impl<'a> Search<'a> {
    pub(crate) fn new(content: &'a Content, lines: &'a mut ReadLines, term: &str) -> Self {
        Self {
            content,
            lines,
            small: term.to_lowercase().encode_utf16().collect(),
            length: term.encode_utf16().count(),
        }
    }

    fn end(&self) -> i32 {
        self.content.buffer().base + self.content.rows() as i32
    }

    /// Looks through one line and the ones that continue it. Going back, a line that continues another
    /// only adds its columns to `from`, and the line it belongs to is searched when its turn comes.
    fn in_line(&mut self, from: &mut Point, is_older: bool) -> Option<Match> {
        let columns = self.content.columns() as i32;
        let buffer = self.content.buffer();
        // The line above can be gone with the history. xterm then goes on in what its ring still holds of
        // it, and the port starts with the first line there is. xterm's bug, kept: past the first slot of the
        // ring there is nothing, and then it finds nothing in the lines that continue it either.
        while buffer.line_at(from.y).is_some_and(|line| line.is_wrapped)
            && (buffer.line_at(from.y - 1).is_some() || !buffer.has_slot(from.y - 1))
        {
            from.x += columns;
            if is_older {
                return None;
            }
            from.y -= 1;
        }
        let joined = self.lines.get(self.content, from.y);
        let offset = characters_before(self.content, from.y, from.x);
        let size = self.small.len();
        let matches = |index: usize| joined.small.get(index..index + size) == Some(&self.small);
        let last = joined.small.len().checked_sub(size)?;
        let found = if is_older {
            (0..=offset.checked_sub(size)?.min(last))
                .rev()
                .find(|index| matches(*index))
        } else {
            (offset..=last).find(|index| matches(*index))
        }?;

        let end = found + self.length;
        let piece_of = |character: usize, first: usize| {
            let later = joined.starts.iter().skip(first + 1);
            first + later.take_while(|start| character >= **start).count()
        };
        let first = piece_of(found, 0);
        let last = piece_of(end, first);
        let column_at = |piece: usize, character: usize| {
            columns_of(
                self.content,
                from.y + piece as i32,
                (character - joined.starts[piece]) as i32,
            )
        };
        let (start, stop) = (column_at(first, found), column_at(last, end));
        Some(Match {
            at: Point {
                x: start,
                y: from.y + first as i32,
            },
            length: stop - start + columns * (last - first) as i32,
        })
    }

    /// `is_searched` says that the row before the first one was searched from its first column, or one
    /// further on, and had no match.
    fn in_rows(&mut self, mut rows: ops::Range<i32>, mut is_searched: bool) -> Option<Match> {
        rows.find_map(|y| {
            // The search of the row above went on into the ones that continue it.
            if mem::replace(&mut is_searched, true) && self.continues(y) {
                return None;
            }
            self.in_line(&mut Point { x: 0, y }, false)
        })
    }

    fn continues(&self, row: i32) -> bool {
        let buffer = self.content.buffer();
        buffer.line_at(row).is_some_and(|line| line.is_wrapped) && buffer.line_at(row - 1).is_some()
    }

    fn from(&mut self, mut start: Point) -> Option<Match> {
        let first = start.y + 1;
        let is_on_line = start.x <= self.content.columns() as i32;
        self.in_line(&mut start, false)
            .or_else(|| self.in_rows(first..self.end(), is_on_line))
    }

    /// Every match from the top, up to `most`.
    pub(crate) fn all(&mut self, most: usize) -> Vec<Match> {
        let columns = self.content.columns() as i32;
        let mut found: Vec<Match> = Vec::new();
        let mut next = self.from(Point::default());
        while let Some(result) = next {
            if found.len() >= most || found.last().is_some_and(|last| last.at == result.at) {
                break;
            }
            found.push(result);
            let end = result.at.x + result.length;
            next = self.from(Point {
                x: end % columns,
                y: result.at.y + end / columns,
            });
        }
        found
    }

    /// The next match towards the end, from the one that is selected.
    pub(crate) fn newer(&mut self, selected: Option<Range>, is_same_term: bool) -> Option<Match> {
        let start = selected.map_or(Point::default(), |range| {
            if is_same_term { range.end } else { range.start }
        });
        let above = 0..start.y;
        self.from(start)
            .or_else(|| self.in_rows(above, false))
            .or_else(|| {
                let y = selected?.start.y;
                self.in_line(&mut Point { x: 0, y }, false)
            })
    }

    /// The next match towards the top, from the one that is selected or from the end.
    pub(crate) fn older(&mut self, selected: Option<Range>, is_same_term: bool) -> Option<Match> {
        let columns = self.content.columns() as i32;
        let bottom = self.end() - 1;
        let mut from = Point {
            x: columns,
            y: bottom,
        };
        let mut start = bottom;
        if let Some(range) = selected {
            from = range.start;
            start = from.y;
            if !is_same_term {
                if let Some(result) = self.in_line(&mut from, false) {
                    return Some(result);
                }
                from = range.end;
                start = from.y;
            }
        }
        if let Some(result) = self.in_line(&mut from, true) {
            return Some(result);
        }
        from.x = from.x.max(columns);
        let around = if start == bottom { bottom + 1 } else { start };
        (0..start)
            .rev()
            .chain((around..=bottom).rev())
            .find_map(|y| {
                from.y = y;
                self.in_line(&mut from, true)
            })
    }
}
