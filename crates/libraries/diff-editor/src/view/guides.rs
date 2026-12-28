//! The lines that show how deep code is indented. A port of `guidesTextModelPart.js`, with the part of
//! `viewModelLines.js` that takes them to rows.

use super::characters::{SPACE, TAB};
use super::rows::{Row, Rows};
use super::text::Text;
use crate::ranges::LineRange;
use crate::ranges::Position;

/// Monaco looks no further than this for the ends of the block a line is in.
const FURTHEST: usize = 50_000;

/// The guide of the block the cursor is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveGuide {
    pub first: usize,
    pub last: usize,
    /// Which guide it is, counted from 1. 0 is for none.
    pub level: usize,
}

/// Blank lines in a row, with how far the lines around them are indented.
#[derive(Clone, Copy)]
struct Blanks {
    lines: LineRange,
    above: Option<usize>,
    below: Option<usize>,
}

/// How many columns a line is indented, or `None` for a blank one: `computeIndentLevel`.
pub(super) fn indent_of(text: &Text, line: usize) -> Option<usize> {
    let tab_size = text.tab_size();
    let mut indent = 0;
    for unit in text.line(line) {
        match *unit {
            SPACE => indent += 1,
            TAB => indent = indent - indent % tab_size + tab_size,
            _ => return Some(indent),
        }
    }
    None
}

/// Reads how deep the lines of a text are.
struct Depths<'text> {
    text: &'text Text,
    off_side: bool,
    /// The blank lines that were looked at last.
    blanks: Option<Blanks>,
}

impl Depths<'_> {
    fn blanks_around(&mut self, line: usize) -> Blanks {
        if let Some(blanks) = self.blanks.filter(|blanks| blanks.lines.contains(line)) {
            return blanks;
        }
        let find = |line: usize| indent_of(self.text, line).map(|indent| (line, indent));
        let above = (1..line).rev().find_map(find);
        let below = (line + 1..=self.text.count()).find_map(find);
        let start = above.map_or(1, |(line, _)| line + 1);
        let end = below.map_or(self.text.count() + 1, |(line, _)| line);
        let blanks = Blanks {
            lines: LineRange::new(start, end),
            above: above.map(|(_, indent)| indent),
            below: below.map(|(_, indent)| indent),
        };
        self.blanks = Some(blanks);
        blanks
    }

    /// How many guides a line has.
    fn level(&mut self, line: usize) -> usize {
        let size = self.text.tab_size();
        if let Some(indent) = indent_of(self.text, line) {
            return indent.div_ceil(size);
        }
        let Blanks { above, below, .. } = self.blanks_around(line);
        match (above, below) {
            (Some(above), Some(below)) if above < below => 1 + above / size,
            (Some(above), Some(below)) if above == below || self.off_side => below.div_ceil(size),
            (Some(_), Some(below)) => 1 + below / size,
            _ => 0,
        }
    }
}

/// How many guides each of these lines has.
#[must_use]
pub fn guides(text: &Text, off_side: bool, first: usize, last: usize) -> Vec<usize> {
    let mut depths = Depths {
        text,
        off_side,
        blanks: None,
    };
    (first..=last).map(|line| depths.level(line)).collect()
}

/// The block a line is in, looked for between two lines.
#[must_use]
pub fn active_guide(
    text: &Text,
    off_side: bool,
    line: usize,
    first: usize,
    last: usize,
) -> ActiveGuide {
    let mut depths = Depths {
        text,
        off_side,
        blanks: None,
    };
    let level = depths.level(line);
    let above = line.checked_sub(1).filter(|line| *line > 0);
    let below = Some(line + 1).filter(|line| *line <= text.count());
    // A line that opens a block, or closes one, shows that block and not the one it is in itself.
    if let Some(below) = below.filter(|below| depths.level(*below) == level + 1) {
        return extend(
            &mut depths,
            ActiveGuide {
                first: below,
                last: below,
                level: level + 1,
            },
            line,
            None,
            Some(last),
        );
    }
    if let Some(above) = above.filter(|above| depths.level(*above) == level + 1) {
        return extend(
            &mut depths,
            ActiveGuide {
                first: above,
                last: above,
                level: level + 1,
            },
            line,
            Some(first),
            None,
        );
    }
    let own = ActiveGuide {
        first: line,
        last: line,
        level,
    };
    if level == 0 {
        return own;
    }
    extend(&mut depths, own, line, Some(first), Some(last))
}

/// Makes a block longer while the lines are as deep as it. The lines next to `line` are looked at even when they are
/// past the ends.
fn extend(
    depths: &mut Depths<'_>,
    mut guide: ActiveGuide,
    line: usize,
    first: Option<usize>,
    last: Option<usize>,
) -> ActiveGuide {
    if let Some(first) = first {
        let from = line
            .saturating_sub(FURTHEST)
            .max(first.min(line - 1))
            .max(1);
        for above in (from..line).rev() {
            if depths.level(above) < guide.level {
                break;
            }
            guide.first = above;
        }
    }
    if let Some(last) = last {
        let to = (line + FURTHEST)
            .min(last.max(line + 1))
            .min(depths.text.count());
        for below in line + 1..=to {
            if depths.level(below) < guide.level {
                break;
            }
            guide.last = below;
        }
    }
    guide
}

/// How many guides each of these rows has: `getViewLinesIndentGuides`.
#[must_use]
pub fn guides_of_rows(
    text: &Text,
    rows: &Rows,
    off_side: bool,
    first: usize,
    last: usize,
) -> Vec<usize> {
    let mut depths = Depths {
        text,
        off_side,
        blanks: None,
    };
    let mut guides = Vec::with_capacity(last + 1 - first);
    let mut row = first;
    while row <= last {
        let Row { line, index } = rows.row(row);
        let count = rows.rows_of(line).saturating_sub(index).max(1);
        // Lines that wrap to the left edge have no guides past their first row. Monaco still draws them in the last row
        // of a line when it is the first one shown.
        let is_blocked = count > 1 && rows.first_column(row + count - 1) == 1;
        let level = depths.level(line);
        for place in 0..count.min(last + 1 - row) {
            guides.push(if is_blocked && (index > 0 || place > 0) {
                0
            } else {
                level
            });
        }
        row += count;
    }
    guides
}

/// The block the cursor's row is in, in rows.
#[must_use]
pub fn active_guide_of_rows(
    text: &Text,
    rows: &Rows,
    off_side: bool,
    row: usize,
    first: usize,
    last: usize,
) -> ActiveGuide {
    let line = |row: usize| rows.row(row).line;
    let guide = active_guide(text, off_side, line(row), line(first), line(last));
    let end = Position::new(guide.last, text.last_column(guide.last));
    let shown = |place| rows.to_rows(text, place, super::wrap::Side::Either).line;
    ActiveGuide {
        first: shown(Position::new(guide.first, 1)),
        last: shown(end),
        level: guide.level,
    }
}
