//! Alt and a click: the arrow keys that take a program's cursor to a cell.
//!
//! Follows `browser/input/MoveToCell.ts` of xterm.js.
//! Copyright (c) 2018 The xterm.js authors. MIT License.

use crate::model::Content;
use crate::model::buffer::Buffer;
use crate::select::Point;

fn is_wrapped(buffer: &Buffer, row: i32) -> bool {
    buffer.line_at(row).is_some_and(|line| line.is_wrapped)
}

/// How many rows above `row` its line started.
fn rows_into_line(content: &Content, row: i32) -> i32 {
    let mut above = row;
    while above >= 0 && above < content.rows() as i32 && is_wrapped(content.buffer(), above) {
        above -= 1;
    }
    row - above
}

fn text_of(buffer: &Buffer, row: i32, start: i32, end: i32) -> String {
    let (start, end) = (start.max(0) as usize, end.max(0) as usize);
    buffer
        .line_at(row)
        .map_or_else(String::new, |line| line.text(false, start, Some(end)))
}

/// How many characters lie between two cells. Forward an emoji counts as two, as in xterm.
fn distance(content: &Content, from: Point, to: Point, forward: bool) -> usize {
    let buffer = content.buffer();
    let last_column = content.columns() as i32 - 1;
    let text_len = |row: i32, start: i32, end: i32| {
        let text = text_of(buffer, row, start, end);
        if forward {
            text.encode_utf16().count()
        } else {
            text.chars().count()
        }
    };
    let (mut start, mut x, mut y) = (from.x, from.x, from.y);
    let mut count = 0;
    while (x, y) != (to.x, to.y) && y >= 0 && y < buffer.lines.len() as i32 {
        x += if forward { 1 } else { -1 };
        if forward && x > last_column {
            count += text_len(y, start, x);
            (x, start) = (0, 0);
            y += 1;
        } else if !forward && x < 0 {
            count += text_len(y, 0, start + 1);
            (x, start) = (last_column, last_column);
            y -= 1;
        }
    }
    count + text_len(y, start.min(x), start.max(x))
}

/// How many times Up or Down moves between two rows, where a wrapped line counts as one row.
fn rows_between(content: &Content, from: i32, to: i32) -> usize {
    let first = from - rows_into_line(content, from);
    let last = to - rows_into_line(content, to);
    let step = if from > to { -1 } else { 1 };
    let rows = (first - last).abs();
    let wrapped = (0..rows)
        .filter(|index| is_wrapped(content.buffer(), first + step * index))
        .count();
    (rows as usize).saturating_sub(wrapped)
}

pub(crate) fn keys_to(content: &Content, target: Point) -> String {
    let buffer = content.buffer();
    let from = Point {
        x: buffer.x,
        y: buffer.y,
    };
    let start = if content.modes().application_cursor_keys {
        "\x1bO"
    } else {
        "\x1b["
    };
    let keys = |count: usize, last: char| format!("{start}{last}").repeat(count);

    if buffer.has_scrollback() {
        // A shell's line: only Left and Right, which move over the ends of the rows.
        if from.y == target.y {
            let last = if from.x > target.x { 'D' } else { 'C' };
            return keys(from.x.abs_diff(target.x) as usize, last);
        }
        let (above, below, last) = if from.y > target.y {
            (target, from, 'D')
        } else {
            (from, target, 'C')
        };
        let columns = content.columns() as i32;
        let count = (columns - above.x) + (below.y - above.y - 1) * columns + 1 + (below.x - 1);
        return keys(usize::try_from(count).unwrap_or(0), last);
    }

    let rows = rows_between(content, from.y, target.y);
    let mut sent = String::new();
    let mut row = from.y;
    if rows > 0 {
        let line_start = Point {
            x: from.x,
            y: from.y - rows_into_line(content, from.y),
        };
        sent += &keys(distance(content, from, line_start, false), 'D');
        row = target.y - rows_into_line(content, target.y);
    }
    sent += &keys(rows, if from.y > target.y { 'A' } else { 'B' });
    let is_right = if from.x < target.x {
        row <= target.y
    } else {
        row < target.y
    };
    let count = distance(content, Point { x: from.x, y: row }, target, is_right);
    sent + &keys(count, if is_right { 'C' } else { 'D' })
}
