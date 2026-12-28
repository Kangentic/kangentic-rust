//! The first lines of the blocks the view is in, which stay at its top. A port of `indentRangeProvider.js`, and of the
//! parts of `foldingRanges.js`, `stickyScrollProvider.js` and `stickyScrollController.js` that say which lines those
//! are.
//!
//! Monaco asks a language's worker for its symbols first, and takes the indentation for a language that has none. This
//! port has no workers and always takes the indentation.

use super::guides::indent_of;
use super::pane::{Pane, ROW_HEIGHT};
use super::text::Text;
use super::wrap::Side;
use crate::ranges::Position;
use crate::tokens::LanguageId;

/// `foldingMaximumRegions`
const MOST_BLOCKS: usize = 5_000;
/// Blocks indented deeper than this are not counted when there are too many.
const DEEPEST: usize = 1_000;
/// `stickyScroll.maxLineCount`
const MOST_LINES: usize = 5;

/// Lines that belong to the first of them, with the blocks inside.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Block {
    pub first: usize,
    pub last: usize,
    pub inside: Vec<Block>,
}

/// What stays at the top.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StickyLines {
    /// The first line of each block, and the line after its last.
    pub blocks: Vec<(usize, usize)>,
    /// How far the last one is pushed out by the end of its block. It is not above 0.
    pub shift: i64,
}

/// A block that is still open, while the lines are read from the last to the first.
#[derive(Clone, Copy)]
struct Open {
    /// Nothing for one that a marker ended.
    indent: Option<usize>,
    /// The block ends above this line.
    end_above: usize,
    line: usize,
}

/// The blocks of a text by its indentation and its `#region` marks, first line and last, from the top:
/// `computeRanges`.
#[must_use]
pub fn blocks_by_indent(text: &Text, language: LanguageId) -> Vec<(usize, usize)> {
    let settings = language.settings();
    let mut found: Vec<(usize, usize, usize)> = Vec::new();
    // What ends at the end of the text. It is indented less than any line.
    let mut text_ends_above = text.count() + 1;
    let mut open: Vec<Open> = Vec::new();
    for line in (1..=text.count()).rev() {
        let Some(indent) = indent_of(text, line) else {
            if settings.off_side {
                match open.last_mut() {
                    Some(last) => last.end_above = line,
                    None => text_ends_above = line,
                }
            }
            continue;
        };
        if let Some(markers) = &settings.markers {
            let content = String::from_utf16_lossy(text.line(line));
            if markers.start.find(&content).is_some() {
                if let Some(index) = open.iter().rposition(|open| open.indent.is_none()) {
                    open.truncate(index + 1);
                    found.push((line, open[index].line, indent));
                    open[index] = Open {
                        indent: Some(indent),
                        end_above: line,
                        line,
                    };
                    continue;
                }
            } else if markers.end.find(&content).is_some() {
                open.push(Open {
                    indent: None,
                    end_above: line,
                    line,
                });
                continue;
            }
        }
        let is_deeper = |open: &Open| open.indent.is_some_and(|own| own > indent);
        if open.last().is_some_and(is_deeper) {
            while open.last().is_some_and(is_deeper) {
                open.pop();
            }
            let end = open.last().map_or(text_ends_above, |open| open.end_above) - 1;
            if end > line {
                found.push((line, end, indent));
            }
        }
        match open.last_mut() {
            Some(last) if last.indent == Some(indent) => last.end_above = line,
            _ => open.push(Open {
                indent: Some(indent),
                end_above: line,
                line,
            }),
        }
    }
    found.reverse();
    if found.len() > MOST_BLOCKS {
        found = least_indented(&found);
    }
    found
        .into_iter()
        .map(|(first, last, _)| (first, last))
        .collect()
}

/// As many as there may be, those that are indented least: `toIndentRanges`.
fn least_indented(found: &[(usize, usize, usize)]) -> Vec<(usize, usize, usize)> {
    let mut counts: Vec<usize> = Vec::new();
    for (_, _, indent) in found.iter().filter(|block| block.2 < DEEPEST) {
        if counts.len() <= *indent {
            counts.resize(indent + 1, 0);
        }
        counts[*indent] += 1;
    }
    let mut entries = 0;
    let mut deepest = counts.len();
    for (indent, count) in counts.iter().enumerate() {
        if entries + count > MOST_BLOCKS {
            deepest = indent;
            break;
        }
        entries += count;
    }
    let mut kept = Vec::with_capacity(MOST_BLOCKS);
    for block in found {
        if block.2 == deepest {
            entries += 1;
        }
        if block.2 < deepest || (block.2 == deepest && entries <= MOST_BLOCKS) {
            kept.push(*block);
        }
    }
    kept
}

/// Puts blocks into the ones around them. They come by their first line.
#[must_use]
pub fn nested(blocks: &[(usize, usize)]) -> Vec<Block> {
    fn close(open: &mut Vec<Block>, whole: &mut Vec<Block>) {
        if let Some(block) = open.pop() {
            match open.last_mut() {
                Some(around) => around.inside.push(block),
                None => whole.push(block),
            }
        }
    }
    let (mut open, mut whole): (Vec<Block>, Vec<Block>) = (Vec::new(), Vec::new());
    for (first, last) in blocks {
        while open.last().is_some_and(|around| around.last < *last) {
            close(&mut open, &mut whole);
        }
        open.push(Block {
            first: *first,
            last: *last,
            inside: Vec::new(),
        });
    }
    while !open.is_empty() {
        close(&mut open, &mut whole);
    }
    whole
}

/// The last of these blocks that starts at a line or above it, or the first of all.
fn index_at(blocks: &[Block], line: usize) -> usize {
    blocks
        .partition_point(|block| block.first <= line)
        .saturating_sub(1)
}

/// Finds the blocks between two lines, each with how many are around it: `getCandidateStickyLinesIntersecting`.
struct Finder {
    first: usize,
    last: usize,
    line_count: usize,
    found: Vec<(usize, usize, usize)>,
}

impl Finder {
    fn look_in(&mut self, blocks: &[Block], depth: usize, around: usize) {
        if blocks.is_empty() {
            return;
        }
        let mut last_first = around;
        for block in &blocks[index_at(blocks, self.first)..=index_at(blocks, self.last)] {
            let after = block.last + 1;
            // Monaco knows no line after the last, so a block that goes to the end of the text never stays.
            let can_stay = after > block.first + 1
                && self.first <= after + 1
                && block.first <= self.last + 1
                && block.first != last_first
                && after <= self.line_count;
            if can_stay {
                last_first = block.first;
                self.found.push((block.first, block.last, depth));
                self.look_in(&block.inside, depth + 1, block.first);
            }
        }
    }
}

/// Which lines stay at the top of the view: `findScrollWidgetState`.
#[must_use]
pub fn sticky_lines(pane: &Pane, blocks: &[Block]) -> StickyLines {
    let whole = |height: usize| i64::try_from(height).unwrap_or(i64::MAX);
    let row_height = whole(ROW_HEIGHT);
    // They take no more than a quarter of the view.
    let quarter = (pane.sizes().height + row_height * 2) / (row_height * 4);
    let most = usize::try_from(quarter).unwrap_or(0).min(MOST_LINES);
    let view = pane.visible();
    let line = |row: usize| pane.rows().row(row).line;
    let mut finder = Finder {
        first: line(view.first),
        last: line(view.last),
        line_count: pane.text().count(),
        found: Vec::new(),
    };
    finder.look_in(blocks, 0, 0);
    let position = pane.down().position();
    let row = |place: Position| pane.rows().to_rows(pane.text(), place, Side::Either).line;
    let mut sticky = StickyLines::default();
    for (first, last, depth) in finder.found {
        let top = whole(depth) * row_height;
        let own_top = whole(pane.layout().top(row(Position::new(first, 1)))) - position;
        let end = Position::new(last, pane.text().last_column(last));
        let own_bottom = whole(pane.layout().bottom(row(end))) - position;
        if own_top < top && top <= own_bottom {
            sticky.blocks.push((first, last + 1));
            if top + row_height > own_bottom {
                sticky.shift = own_bottom - top - row_height;
            }
        }
        // In a view too low for even one, this can let all of them stay, as in the original.
        if sticky.blocks.len() == most {
            break;
        }
    }
    sticky
}
