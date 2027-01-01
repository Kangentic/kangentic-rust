//! The deleted lines of an inline view, which stand between the lines of the changed text. A port of `renderLines.js`.

use crate::ranges::{LineRange, Position, Range};
use crate::tokens::TokenStyle;
use crate::view::draw::line::{
    DecorationKind, LineDecoration, LineInput, Place, Places, SpaceSigns, columns_of, draw_line,
};
use crate::view::text::Text;
use crate::view::text::wrap::{Breaks, ShownPlace};

/// What the lines are drawn from.
pub struct DeletedLines<'input> {
    pub original: &'input Text,
    pub lines: LineRange,
    /// Where each token of a line ends, and how it looks.
    pub tokens: &'input dyn Fn(usize) -> Vec<(usize, TokenStyle)>,
    /// How a line is broken where the changed text is shown.
    pub breaks: &'input dyn Fn(usize) -> Option<Breaks>,
    /// The deleted text in the lines.
    pub deleted: &'input [Range],
    /// The one of the changed text.
    pub tab_size: usize,
    pub row_height: usize,
    pub longest: Option<usize>,
    pub shows_control_characters: bool,
    pub space_signs: Option<SpaceSigns>,
}

/// One drawn row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeletedRow {
    pub line: usize,
    /// The units of the line before it.
    pub first_offset: usize,
    pub places: Places,
}

/// Where the browser's own selection starts or ends in the drawn lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PagePlace {
    pub row: usize,
    /// The piece is the number of the element among its siblings. For a row that is the row.
    pub place: Place,
    /// How long the text in that element is.
    pub length: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DrawnDeletedLines {
    pub html: String,
    pub rows: Vec<DeletedRow>,
    /// How many columns the widest row has.
    pub columns: usize,
}

impl DrawnDeletedLines {
    /// `getModelPositionAt`
    fn position(&self, PagePlace { row, place, length }: PagePlace) -> Option<Position> {
        let row = self.rows.get(row)?;
        let offset = row.first_offset + row.places.offset_of(place, length);
        Some(Position::new(row.line, offset + 1))
    }

    /// The original text between two places, in any order.
    #[must_use]
    pub fn copy(&self, original: &Text, [one, other]: [PagePlace; 2]) -> Option<String> {
        let range = Range::new(self.position(one)?, self.position(other)?);
        Some(original.between(original.valid_range(range), original.line_end()))
    }
}

/// How much room deleted lines take, which has to be known before any of them is drawn.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeletedSize {
    /// How many rows each line is drawn in.
    pub rows: Vec<usize>,
    /// How many columns the widest row has.
    pub columns: usize,
}

/// Where the row of a line starts, or where the line ends for the one after the last.
fn start_of(units: &[u16], breaks: Option<&Breaks>, index: usize) -> usize {
    match breaks {
        Some(breaks) if index < breaks.count() => breaks.to_line(ShownPlace {
            index,
            offset: breaks.first_offset(index),
        }),
        _ if index == 0 => 0,
        _ => units.len(),
    }
}

/// What [`draw_deleted_lines`] would come to.
#[must_use]
pub fn measure_deleted_lines(input: &DeletedLines<'_>) -> DeletedSize {
    let mut size = DeletedSize::default();
    for line in input.lines.start..input.lines.end {
        let units = input.original.line(line);
        let breaks = (input.breaks)(line);
        let count = breaks.as_ref().map_or(1, Breaks::count);
        for index in 0..count {
            let start_of = |index| start_of(units, breaks.as_ref(), index);
            let row = &units[start_of(index)..start_of(index + 1)];
            let row = &row[..input
                .longest
                .map_or(row.len(), |longest| longest.min(row.len()))];
            let columns = columns_of(row, input.tab_size, input.shows_control_characters);
            size.columns = size.columns.max(columns);
        }
        size.rows.push(count);
    }
    size
}

/// The decorations of a line, with their ends counted in units: `LineDecoration.filter`.
fn on_line(deleted: &[Range], line: usize) -> Vec<(usize, usize)> {
    deleted
        .iter()
        .filter(|range| range.start.line <= line && line <= range.end.line && !range.is_empty())
        .map(|Range { start, end }| {
            (
                if start.line == line {
                    start.column - 1
                } else {
                    0
                },
                if end.line == line {
                    end.column - 1
                } else {
                    usize::MAX
                },
            )
        })
        .collect()
}

fn decoration(start: usize, end: usize) -> LineDecoration {
    LineDecoration {
        start,
        end,
        kind: DecorationKind::Regular,
        class: "char-delete".into(),
    }
}

/// The part of the tokens between two offsets.
fn tokens_between(
    tokens: &[(usize, TokenStyle)],
    from: usize,
    to: usize,
) -> Vec<(usize, TokenStyle)> {
    let first = tokens.partition_point(|(end, _)| *end <= from);
    let last = tokens.partition_point(|(end, _)| *end < to);
    let between = tokens.iter().take(last + 1).skip(first);
    between
        .map(|(end, style)| ((*end).min(to) - from, *style))
        .collect()
}

#[must_use]
pub fn draw_deleted_lines(input: &DeletedLines<'_>) -> DrawnDeletedLines {
    let class = if input.deleted.is_empty() {
        "view-line char-delete"
    } else {
        "view-line"
    };
    let mut drawn = DrawnDeletedLines::default();
    for line in input.lines.start..input.lines.end {
        let units = input.original.line(line);
        let tokens = (input.tokens)(line);
        let decorations = on_line(input.deleted, line);
        let breaks = (input.breaks)(line);
        let count = breaks.as_ref().map_or(1, Breaks::count);
        for index in 0..count {
            let start_of = |index| start_of(units, breaks.as_ref(), index);
            let (from, to) = (start_of(index), start_of(index + 1));
            let (tokens, decorations) = if breaks.is_some() {
                let decorations = decorations
                    .iter()
                    .filter(|(start, end)| *end > from && *start < to)
                    .map(|(start, end)| {
                        decoration(start.saturating_sub(from), (*end).min(to) - from)
                    });
                (tokens_between(&tokens, from, to), decorations.collect())
            } else {
                let decorations = decorations
                    .iter()
                    .map(|(start, end)| decoration(*start, *end));
                (tokens.clone(), decorations.collect())
            };
            let row = draw_line(LineInput {
                text: &units[from..to],
                tokens: &tokens,
                decorations,
                indent: 0,
                tab_size: input.tab_size,
                start_visible_column: 0.0,
                longest: input.longest,
                shows_control_characters: input.shows_control_characters,
                space_signs: input.space_signs,
                keeps_words: false,
            });
            let top = drawn.rows.len() * input.row_height;
            drawn.html.push_str(&format!(
                "<div class=\"{class}\" style=\"top:{top}px;width:1000000px;\">{}</div>",
                row.html
            ));
            let columns = row.places.all().1.last().copied().unwrap_or(0);
            drawn.columns = drawn.columns.max(columns);
            drawn.rows.push(DeletedRow {
                line,
                first_offset: from,
                places: row.places,
            });
        }
    }
    drawn
}
