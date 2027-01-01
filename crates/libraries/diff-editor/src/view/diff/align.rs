//! The zones that keep the same lines of the two texts at the same height. A port of `diffEditorViewZones.js`.

use std::cmp::Ordering;
use std::iter::Peekable;
use std::vec::IntoIter;

use crate::ranges::{Change, LineRange};
use crate::view::draw::layout::Zone;
use crate::view::draw::rows::Rows;
use crate::view::text::Text;

/// What a line takes besides its own row, in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Added {
    pub line: usize,
    pub height: usize,
}

/// Lines of both texts that go side by side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Alignment {
    pub original: LineRange,
    pub modified: LineRange,
    pub original_height: usize,
    pub modified_height: usize,
    /// Which change they are in.
    pub change: Option<usize>,
}

/// The wrapped rows of each line and the zones that are not of the comparison: `getAdditionalLineHeights`. `zones` are
/// in the order they stand in.
#[must_use]
pub fn added_heights(
    rows: &Rows,
    line_count: usize,
    zones: &[Zone],
    row_height: usize,
) -> Vec<Added> {
    let in_zones: Vec<Added> = zones
        .iter()
        .map(|zone| Added {
            line: if zone.after == 0 {
                0
            } else {
                rows.row(zone.after).line
            },
            height: zone.height,
        })
        .collect();
    let in_rows = (1..=line_count).filter_map(|line| {
        let count = rows.rows_of(line);
        (count > 1).then(|| Added {
            line,
            height: row_height * (count - 1),
        })
    });
    let mut in_rows = in_rows.peekable();
    let mut in_zones = in_zones.into_iter().peekable();
    let mut joined = Vec::new();
    // Of two zones after one line only the first is added to its rows.
    loop {
        let next = match (in_zones.peek(), in_rows.peek()) {
            (Some(zone), Some(row)) => match zone.line.cmp(&row.line) {
                Ordering::Less => in_zones.next(),
                Ordering::Greater => in_rows.next(),
                Ordering::Equal => in_zones
                    .next()
                    .zip(in_rows.next())
                    .map(|(zone, row)| Added {
                        line: zone.line,
                        height: zone.height + row.height,
                    }),
            },
            (Some(_), None) => in_zones.next(),
            (None, _) => in_rows.next(),
        };
        let Some(next) = next else {
            return joined;
        };
        joined.push(next);
    }
}

struct Aligner {
    original: Peekable<IntoIter<Added>>,
    modified: Peekable<IntoIter<Added>>,
    row_height: usize,
    /// Where the lines after the last change start, or 0 before the first.
    done: (usize, usize),
    found: Vec<Alignment>,
}

/// Takes what the lines before `end` add.
fn taken(added: &mut Peekable<IntoIter<Added>>, end: usize) -> usize {
    let mut height = 0;
    while let Some(next) = added.next_if(|next| next.line < end) {
        height += next.height;
    }
    height
}

impl Aligner {
    /// `handleAlignmentsOutsideOfDiffs`
    fn unchanged_until(&mut self, original_end: usize, modified_end: usize) {
        loop {
            let original = self.original.peek().filter(|next| next.line < original_end);
            let modified = self.modified.peek().filter(|next| next.line < modified_end);
            let distances = (
                original.map(|next| next.line - self.done.0),
                modified.map(|next| next.line - self.done.1),
            );
            let distance = match distances {
                (Some(original), Some(modified)) => original.min(modified),
                (Some(distance), None) | (None, Some(distance)) => distance,
                (None, None) => return,
            };
            let height_at = |added: &mut Peekable<IntoIter<Added>>, is_there: bool| {
                self.row_height
                    + if is_there {
                        added.next().map_or(0, |next| next.height)
                    } else {
                        0
                    }
            };
            let original_height = height_at(&mut self.original, distances.0 == Some(distance));
            let modified_height = height_at(&mut self.modified, distances.1 == Some(distance));
            self.found.push(Alignment {
                original: LineRange::of_length(self.done.0 + distance, 1),
                modified: LineRange::of_length(self.done.1 + distance, 1),
                original_height,
                modified_height,
                change: None,
            });
        }
    }

    fn changed(&mut self, index: usize, original: LineRange, modified: LineRange) {
        let original_added = taken(&mut self.original, original.end);
        let modified_added = taken(&mut self.modified, modified.end);
        self.found.push(Alignment {
            original,
            modified,
            original_height: original.len() * self.row_height + original_added,
            modified_height: modified.len() * self.row_height + modified_added,
            change: Some(index),
        });
    }
}

/// `computeRangeAlignment`. `inside_changes` also aligns the lines in a change that hold some unchanged text.
#[must_use]
pub fn align(
    changes: &[Change],
    original_text: &Text,
    original_added: Vec<Added>,
    modified_added: Vec<Added>,
    row_height: usize,
    inside_changes: bool,
) -> Vec<Alignment> {
    let mut aligner = Aligner {
        original: original_added.into_iter().peekable(),
        modified: modified_added.into_iter().peekable(),
        row_height,
        done: (0, 0),
        found: Vec::new(),
    };
    for (index, change) in changes.iter().enumerate() {
        aligner.unchanged_until(change.original.start, change.modified.start);
        let mut done = (change.original.start, change.modified.start);
        let mut is_first = true;
        let mut emit = |original: usize, modified: usize, is_last: bool| {
            if original < done.0 || modified < done.1 {
                return;
            }
            let is_aligned = original == done.0 || modified == done.1;
            if !std::mem::take(&mut is_first) && !is_last && is_aligned {
                return;
            }
            let originals = LineRange::new(done.0, original);
            let modifieds = LineRange::new(done.1, modified);
            if originals.is_empty() && modifieds.is_empty() {
                return;
            }
            aligner.changed(index, originals, modifieds);
            done = (original, modified);
        };
        if inside_changes {
            for inner in change.inner.iter().flatten() {
                if inner.original.start.column > 1 && inner.modified.start.column > 1 {
                    emit(inner.original.start.line, inner.modified.start.line, false);
                }
                let end = inner.original.end;
                let is_known = end.line <= original_text.count();
                if !is_known || end.column < original_text.last_column(end.line) {
                    emit(end.line, inner.modified.end.line, false);
                }
            }
        }
        emit(change.original.end, change.modified.end, true);
        aligner.done = (change.original.end, change.modified.end);
    }
    aligner.unchanged_until(usize::MAX, usize::MAX);
    aligner.found
}

/// Who put a zone there. After the same line they stand in this order.
///
/// The original keeps the order in which they were added. But any zone of another maker lets it take its own out and add
/// them again a moment later, those of the changes first, so they always come after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Maker {
    /// The room for the find widget.
    Find,
    Changes,
    Folds,
}

/// What a zone of the comparison shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filling {
    /// Slanted lines, for lines that are only in the other text.
    Nothing,
    /// The same, and red beside it. The numbers of the deleted lines stand there.
    Deleted,
    /// The deleted lines of a change.
    DeletedLines(usize),
}

impl Filling {
    /// The change whose deleted lines are drawn there.
    #[must_use]
    pub const fn deleted_lines(self) -> Option<usize> {
        match self {
            Self::DeletedLines(change) => Some(change),
            Self::Nothing | Self::Deleted => None,
        }
    }
}

/// Room after a line of the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineZone {
    pub after: usize,
    pub height: usize,
    pub filling: Filling,
}

/// The zones of the original and of the changed text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LineZones {
    pub original: Vec<LineZone>,
    pub modified: Vec<LineZone>,
}

/// The zones that make up for the difference in height. `deleted_rows` says in how many rows a deleted line is drawn
/// between the lines of the changed text, for an inline view only.
#[must_use]
pub fn zones(
    alignments: &[Alignment],
    row_height: usize,
    deleted_rows: Option<&dyn Fn(usize) -> usize>,
) -> LineZones {
    let mut zones = LineZones::default();
    let fill = |after, height| LineZone {
        after,
        height,
        filling: Filling::Nothing,
    };
    for alignment in alignments {
        let original_end = alignment.original.end - 1;
        if let (Some(change), Some(deleted_rows)) = (alignment.change, deleted_rows) {
            if !alignment.original.is_empty() {
                let mut count = 0;
                for line in alignment.original.start..alignment.original.end {
                    let rows = deleted_rows(line);
                    count += rows;
                    // The original shows only its line numbers here, and never wraps. The zone goes one line lower than
                    // the one that is wrapped, as it does in monaco.
                    if rows > 1 {
                        zones.original.push(fill(line, (rows - 1) * row_height));
                    }
                }
                zones.modified.push(LineZone {
                    after: alignment.modified.start - 1,
                    height: count * row_height,
                    filling: Filling::DeletedLines(change),
                });
            }
            zones.original.push(LineZone {
                after: original_end,
                height: alignment.modified_height,
                filling: Filling::Deleted,
            });
        } else if alignment.modified_height > alignment.original_height {
            let height = alignment.modified_height - alignment.original_height;
            zones.original.push(fill(original_end, height));
        } else {
            let height = alignment.original_height - alignment.modified_height;
            zones
                .modified
                .push(fill(alignment.modified.end - 1, height));
        }
    }
    zones
}
