//! What is drawn behind and beside the rows: the current line, the selection, indent guides, decorations, blanks and
//! line numbers. A port of the overlays under `editor/browser/viewParts`.
//!
//! Each row gets one text for behind it and one for the margin. The page draws a row again only when its text changed.

use std::fmt::Write as _;
use std::rc::Rc;

use super::guides::{active_guide_of_rows, guides_of_rows};
use super::rows::Rows;
use super::spaces::{SpaceDrawing, draw_spaces};
use crate::ranges::{Position, Range};
use crate::view::cursor::Selection;
use crate::view::scroll::round;
use crate::view::text::Text;
use crate::view::text::wrap::{ShownLine, Side, as_float};

/// What color a mark has in the ruler beside the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RulerColor {
    Bracket,
    Found,
    Same,
    Word,
    Unusual,
    /// The line that a typed number leads to. It is as wide as the ruler.
    Previewed,
}

/// How something in the text is marked. Each class is for another place.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// Behind the text.
    pub class: Option<Rc<str>>,
    /// On the text itself.
    pub inline_class: Option<Rc<str>>,
    /// Behind the whole margin.
    pub margin_class: Option<Rc<str>>,
    /// To the left of the line numbers.
    pub glyph_class: Option<Rc<str>>,
    /// Between the line numbers and the text.
    pub sign_class: Option<Rc<str>>,
    /// On the line number.
    pub number_class: Option<Rc<str>>,
    /// In the ruler beside the text.
    pub ruler: Option<RulerColor>,
    /// Whether the class is behind the whole line.
    pub is_whole_line: bool,
    /// Whether an empty range is drawn as wide as a character.
    pub shows_empty: bool,
    /// Whether a line it goes on after is filled to the right end.
    pub fills_break: bool,
    /// Which is on top.
    pub order: i32,
}

/// A mark on a piece of the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decoration {
    pub range: Range,
    pub look: Rc<Look>,
}

impl Decoration {
    /// The same mark on the rows.
    fn on_rows(&self, text: &Text, rows: &Rows) -> Self {
        let Range { start, end } = self.range;
        let range = if self.look.is_whole_line {
            let end = Position::new(end.line, text.last_column(end.line));
            let end = rows.to_rows(text, end, Side::Right);
            // A hidden first line stands for the next one that is shown.
            let shown = (start.line..=text.count()).find(|line| rows.is_shown(*line));
            let start = shown.map_or(end, |line| {
                rows.to_rows(text, Position::new(line, 1), Side::Left)
            });
            Range::new(start, end)
        } else {
            rows.range_to_rows(text, self.range, Side::Right)
        };
        Self {
            range,
            look: Rc::clone(&self.look),
        }
    }
}

/// The marks of a text in its order. A long diff has thousands, and each frame asks for the few in view.
#[derive(Default)]
pub struct Marks {
    all: Vec<Decoration>,
    /// The last line that each one or one before it reaches.
    reaches: Vec<usize>,
    /// Those with a color in the ruler.
    on_ruler: Vec<usize>,
}

impl Marks {
    #[must_use]
    pub fn new(mut all: Vec<Decoration>) -> Self {
        all.sort_by_key(|mark| (mark.range.start, mark.range.end));
        let reaches = all.iter().scan(0, |last, mark| {
            *last = mark.range.end.line.max(*last);
            Some(*last)
        });
        let on_ruler = (0..all.len()).filter(|index| all[*index].look.ruler.is_some());
        Self {
            reaches: reaches.collect(),
            on_ruler: on_ruler.collect(),
            all,
        }
    }

    /// All that touch the lines from `first` to `last`, and maybe some between those that do not.
    #[must_use]
    pub fn near(&self, first: usize, last: usize) -> &[Decoration] {
        let start = self.reaches.partition_point(|reach| *reach < first);
        let end = self
            .all
            .partition_point(|mark| mark.range.start.line <= last);
        self.all.get(start..end).unwrap_or_default()
    }

    pub fn on_ruler(&self, color: RulerColor) -> impl Iterator<Item = &Decoration> {
        let marks = self.on_ruler.iter().map(|index| &self.all[*index]);
        marks.filter(move |mark| mark.look.ruler == Some(color))
    }
}

/// The marks that reach the rows in view, on those rows. `marks` are in the order of the text.
///
/// Which ones are found goes by the text, not by the rows, as in the original's `getDecorationsInRange`: one that starts
/// in a fold below the last row is not among them, although it would stand for the end of that row.
#[must_use]
pub fn marks_in_view(
    marks: &[Decoration],
    text: &Text,
    rows: &Rows,
    first: usize,
    last: usize,
) -> Vec<Decoration> {
    let from = rows.to_text(text, Position::new(first, rows.first_column(first)));
    let to = rows.to_text(text, Position::new(last, rows.last_column(text, last)));
    let mut asked = Vec::new();
    if to.line - from.line <= last - first {
        asked.push(Range::new(Position::new(from.line, 1), to));
    } else {
        let mut start = None;
        for line in from.line..=to.line {
            if rows.is_shown(line) {
                start = start.or(Some(if line == from.line {
                    from
                } else {
                    Position::new(line, 1)
                }));
            } else if let Some(start) = start.take() {
                asked.push(Range::new(
                    start,
                    Position::new(line - 1, text.last_column(line - 1)),
                ));
            }
        }
        asked.extend(start.map(|start| Range::new(start, to)));
    }
    marks
        .iter()
        .filter(|mark| asked.iter().any(|asked| touch(*asked, mark.range)))
        .map(|mark| mark.on_rows(text, rows))
        .collect()
}

/// A part of a row, in pixels from the left of the text.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Piece {
    pub left: f64,
    pub width: f64,
}

/// The pieces from the left on, with those as one that touch each other: `_mergeAdjacentRanges`.
#[must_use]
pub fn joined(mut pieces: Vec<Piece>) -> Vec<Piece> {
    pieces.sort_by(|one, other| one.left.total_cmp(&other.left));
    let mut joined: Vec<Piece> = Vec::with_capacity(pieces.len());
    for piece in pieces {
        match joined.last_mut() {
            // Browsers leave less than a pixel between two that belong together.
            Some(last) if last.left + last.width + 0.9 >= piece.left => {
                last.width = last.width.max(piece.left + piece.width - last.left);
            }
            _ => joined.push(piece),
        }
    }
    joined
}

/// Where the characters between two columns of a row are.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Measured {
    /// Not rounded, and only more than one when some of them run from right to left.
    pub pieces: Vec<Piece>,
    /// Whether they are past the part of a long row that is drawn.
    pub is_past_end: bool,
}

/// Where the characters of the drawn rows are.
pub trait Measure {
    /// `None` is for a row that is not drawn.
    fn pieces(&mut self, row: usize, from: usize, to: usize) -> Option<Measured>;
}

/// The widths the drawing needs, in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Widths {
    /// A character of usual width, and a space.
    pub half: f64,
    pub space: f64,
    /// All of the text, seen or not.
    pub scroll: i64,
    /// The part of the text that is seen.
    pub content: i64,
    /// The margin.
    pub margin: i64,
    pub numbers_left: i64,
    pub numbers_width: i64,
    pub signs_left: i64,
    pub signs_width: i64,
}

/// What the rows in view are drawn from.
pub struct Frame<'view> {
    pub text: &'view Text,
    pub rows: &'view Rows,
    pub off_side: bool,
    /// The first and the last row in view.
    pub first: usize,
    pub last: usize,
    /// The rows in view, as they are shown.
    pub lines: &'view [&'view ShownLine],
    /// The selections in rows, the main one first.
    pub selections: &'view [Selection],
    /// The row of the cursor, whose indent stands out. None before the cursor ever moved.
    pub guided_row: Option<usize>,
    /// The line whose number is bold. That is not always the one the cursor is in now, see [`crate::view::pane::Pane`].
    pub current_line: usize,
    /// The marks in rows, in the order of the text.
    pub decorations: &'view [Decoration],
    pub widths: Widths,
    pub row_height: usize,
    /// The column the lines wrap at, when a sign for it is shown or not.
    pub wraps_at: Option<usize>,
    pub shows_wrapping: bool,
    pub spaces: Option<SpaceDrawing<'view>>,
    /// Whether the line numbers have the class for the font of Linux.
    pub is_linux: bool,
}

/// The texts of the rows in view.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Overlays {
    pub content: Vec<String>,
    pub margin: Vec<String>,
}

/// The pieces of a range in one row, rounded.
struct RowPieces {
    row: usize,
    pieces: Vec<Piece>,
    is_past_end: bool,
    goes_on: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Corner {
    /// Round to the outside.
    Outer,
    /// Round to the inside, next to a longer row.
    Inner,
    Flat,
}

/// The corners of a selected row at one of its ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Corners {
    top: Corner,
    bottom: Corner,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct SelectedRow {
    row: usize,
    start: Corners,
    end: Corners,
}

/// The corners of the last drawing, for each selection. A row at the edge of the view keeps them, so it need not be
/// drawn again.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SelectionEdges(Vec<Vec<SelectedRow>>);

impl Frame<'_> {
    fn count(&self) -> usize {
        self.last + 1 - self.first
    }

    /// `linesVisibleRangesForRange`
    fn pieces(
        &self,
        range: Range,
        with_breaks: bool,
        measure: &mut impl Measure,
    ) -> Vec<RowPieces> {
        let from = range.start.line.max(self.first);
        let to = range.end.line.min(self.last);
        (from..=to)
            .filter_map(|row| {
                let start = if row == range.start.line {
                    range.start.column
                } else {
                    1
                };
                let goes_on = row != range.end.line;
                let end = if goes_on {
                    self.rows.last_column(self.text, row)
                } else {
                    range.end.column
                };
                let Measured {
                    mut pieces,
                    is_past_end,
                } = measure.pieces(row, start, end)?;
                if with_breaks
                    && goes_on
                    && self.rows.row(row).line != self.rows.row(row + 1).line
                    && let Some(last) = pieces.last_mut()
                {
                    last.width += self.widths.half;
                }
                for piece in &mut pieces {
                    *piece = Piece {
                        left: round(piece.left),
                        width: round(piece.width),
                    };
                }
                Some(RowPieces {
                    row,
                    pieces,
                    is_past_end,
                    goes_on,
                })
            })
            .collect()
    }

    fn left(&self, row: usize, column: usize, measure: &mut impl Measure) -> Option<f64> {
        let Measured { pieces, .. } = measure.pieces(row, column, column)?;
        pieces.first().map(|piece| round(piece.left))
    }

    /// The row's text in a list, when the row is in view.
    fn at<'texts>(&self, texts: &'texts mut [String], row: usize) -> Option<&'texts mut String> {
        texts.get_mut(row.checked_sub(self.first)?)
    }

    fn draw_current_line(&self, overlays: &mut Overlays) {
        let is_empty = self
            .selections
            .iter()
            .all(|selection| selection.range().is_empty());
        let margin = |is_empty: bool| {
            let both = if is_empty {
                " current-line-margin-both"
            } else {
                ""
            };
            format!(
                "<div class=\"current-line{both}\" style=\"width:{}px\"></div>",
                self.widths.margin
            )
        };
        let content = |exact: &str| {
            format!(
                "<div class=\"current-line{exact}\" style=\"width:{}px;\"></div>",
                self.widths.scroll.max(self.widths.content)
            )
        };
        // For each row in view with something to draw, whether a cursor is in it and not only in its line.
        let mut drawn: Vec<Option<bool>> = vec![None; self.count()];
        for Selection { cursor, .. } in self.selections {
            let rows = if self.wraps_at.is_some() {
                let line = self.rows.row(cursor.line).line;
                let first = self.rows.first_row(line);
                first..=first + self.rows.rows_of(line).max(1) - 1
            } else {
                cursor.line..=cursor.line
            };
            for row in (*rows.start()).max(self.first)..=(*rows.end()).min(self.last) {
                let is_exact = &mut drawn[row - self.first];
                *is_exact = Some(*is_exact == Some(true) || row == cursor.line);
            }
        }
        for (row, is_exact) in (self.first..).zip(drawn) {
            let Some(is_exact) = is_exact else { continue };
            let exact = if is_exact { " current-line-exact" } else { "" };
            if let Some(text) = self.at(&mut overlays.margin, row) {
                text.push_str(&margin(is_empty));
            }
            if is_empty && let Some(text) = self.at(&mut overlays.content, row) {
                text.push_str(&content(exact));
            }
        }
    }

    fn draw_selection(
        &self,
        edges: &mut SelectionEdges,
        measure: &mut impl Measure,
        texts: &mut [String],
    ) {
        let has_several = self.selections.len() > 1;
        // The inner corners of all selections are below the rest of all, or one would cover another.
        let mut above = vec![String::new(); if has_several { texts.len() } else { 0 }];
        edges.0.resize_with(self.selections.len(), Vec::new);
        for (selection, edges) in self.selections.iter().zip(&mut edges.0) {
            if selection.range().is_empty() {
                edges.clear();
                continue;
            }
            let selected = self.pieces(selection.range(), true, measure);
            let has_gaps = selected.iter().any(|row| row.pieces.len() > 1);
            let corners = if has_gaps {
                Vec::new()
            } else {
                self.corners(&selected, edges)
            };
            let last = selected.len().saturating_sub(1);
            for (index, RowPieces { row, pieces, .. }) in selected.iter().enumerate() {
                // Several that touch stay apart by a pixel.
                let gaps = [
                    has_several && index == 0,
                    has_several && index == last && index > 0,
                ];
                let (text, mut above) = (
                    &mut texts[row - self.first],
                    above.get_mut(row - self.first),
                );
                for piece in pieces {
                    let corners = corners.get(index);
                    draw_inner_corners(text, *piece, corners, gaps);
                    draw_selected(above.as_deref_mut().unwrap_or(text), *piece, corners, gaps);
                }
            }
            *edges = corners;
        }
        for (text, above) in texts.iter_mut().zip(above) {
            text.push_str(&above);
        }
    }

    /// `_enrichVisibleRangesWithStyle`
    fn corners(&self, selected: &[RowPieces], before: &[SelectedRow]) -> Vec<SelectedRow> {
        let near = |one: f64, other: f64| (one - other).abs() < self.widths.half / 4.0;
        let ends = |index: usize| {
            let piece = selected.get(index)?.pieces.first()?;
            Some((piece.left, piece.left + piece.width))
        };
        let kept = |row: usize, edge: usize| {
            before
                .iter()
                .find(|kept| kept.row == row)
                .copied()
                .filter(|_| row == edge)
        };
        let last = selected.len().saturating_sub(1);
        (0..selected.len())
            .filter_map(|index| {
                let row = selected[index].row;
                let (left, right) = ends(index)?;
                let round = Corners {
                    top: Corner::Outer,
                    bottom: Corner::Outer,
                };
                let (mut start, mut end) = (round, round);
                if let Some((other_left, other_right)) = index.checked_sub(1).and_then(ends) {
                    if near(left, other_left) {
                        start.top = Corner::Flat;
                    } else if left > other_left {
                        start.top = Corner::Inner;
                    }
                    if near(right, other_right) {
                        end.top = Corner::Flat;
                    } else if other_left < right && right < other_right {
                        end.top = Corner::Inner;
                    }
                } else if let Some(kept) = kept(row, self.first) {
                    (start.top, end.top) = (kept.start.top, kept.end.top);
                }
                if let Some((other_left, other_right)) = ends(index + 1) {
                    if near(left, other_left) {
                        start.bottom = Corner::Flat;
                    } else if other_left < left && left < other_right {
                        start.bottom = Corner::Inner;
                    }
                    if near(right, other_right) {
                        end.bottom = Corner::Flat;
                    } else if right < other_right {
                        end.bottom = Corner::Inner;
                    }
                } else if index == last
                    && let Some(kept) = kept(row, self.last)
                {
                    (start.bottom, end.bottom) = (kept.start.bottom, kept.end.bottom);
                }
                Some(SelectedRow { row, start, end })
            })
            .collect()
    }

    fn draw_guides(&self, measure: &mut impl Measure, texts: &mut [String]) {
        let last = (self.last + 1).min(self.rows.count());
        let levels = guides_of_rows(self.text, self.rows, self.off_side, self.first, last);
        let active = self.guided_row.map(|row| {
            active_guide_of_rows(self.text, self.rows, self.off_side, row, self.first, last)
        });
        let size = self.text.tab_size();
        let furthest = self
            .wraps_at
            .map(|column| as_float(column) * self.widths.half);
        for ((row, text), level) in (self.first..).zip(texts).zip(levels) {
            if level == 0 {
                continue;
            }
            let start = self.left(row, 1, measure).unwrap_or(0.0);
            for guide in 0..level {
                let left = start + as_float(guide * size) * self.widths.space;
                if left > crate::view::scroll::float(self.widths.scroll)
                    || furthest.is_some_and(|furthest| furthest > 0.0 && left > furthest)
                {
                    break;
                }
                let is_active = active.is_some_and(|active| {
                    (active.first..=active.last).contains(&row) && guide + 1 == active.level
                });
                let active = if is_active { " indent-active" } else { "" };
                push(
                    text,
                    format_args!(
                        "<div class=\"core-guide core-guide-indent lvl-{}{active} vertical\" style=\"left:{left}px;width:{}px\"></div>",
                        guide % 30,
                        self.widths.space,
                    ),
                );
            }
        }
    }

    fn draw_decorations(&self, measure: &mut impl Measure, texts: &mut [String]) {
        let mut marks: Vec<(&str, &Decoration)> = self
            .decorations
            .iter()
            .filter_map(|decoration| Some((decoration.look.class.as_deref()?, decoration)))
            .collect();
        marks.sort_by(|(class, one), (other_class, other)| {
            let place = |decoration: &Decoration| (decoration.range.start, decoration.range.end);
            (one.look.order, class, place(one)).cmp(&(other.look.order, other_class, place(other)))
        });
        for (class, Decoration { range, .. }) in
            marks.iter().filter(|(_, mark)| mark.look.is_whole_line)
        {
            for row in range.start.line.max(self.first)..=range.end.line.min(self.last) {
                if let Some(text) = self.at(texts, row) {
                    push(
                        text,
                        format_args!(
                            "<div class=\"cdr {class}\" style=\"left:0;width:100%;\"></div>"
                        ),
                    );
                }
            }
        }
        // Ones of the same class that touch are drawn as one, with the look of the first.
        let mut open: Option<(&str, Range, &Look)> = None;
        for (class, decoration) in marks.iter().filter(|(_, mark)| !mark.look.is_whole_line) {
            let look = &*decoration.look;
            let mut range = decoration.range;
            if look.shows_empty && range.end.column == 1 && range.end.line != range.start.line {
                let row = range.end.line - 1;
                range.end = Position::new(row, self.rows.last_column(self.text, row));
            }
            if let Some((open_class, open_range, open_look)) = &mut open
                && open_class == class
                && open_look.shows_empty == look.shows_empty
                && touch(*open_range, range)
            {
                open_range.start = open_range.start.min(range.start);
                open_range.end = open_range.end.max(range.end);
                continue;
            }
            if let Some((class, range, look)) = open.replace((class, range, look)) {
                self.draw_decoration(class, range, look, measure, texts);
            }
        }
        if let Some((class, range, look)) = open {
            self.draw_decoration(class, range, look, measure, texts);
        }
    }

    fn draw_decoration(
        &self,
        class: &str,
        range: Range,
        look: &Look,
        measure: &mut impl Measure,
        texts: &mut [String],
    ) {
        for RowPieces {
            row,
            mut pieces,
            is_past_end,
            goes_on,
        } in self.pieces(range, class == "findMatch", measure)
        {
            let Some(text) = self.at(texts, row).filter(|_| !is_past_end) else {
                continue;
            };
            let is_one = pieces.len() == 1;
            if let [piece] = &mut *pieces
                && look.shows_empty
                && piece.width < self.widths.half
            {
                let center = round(piece.left + piece.width / 2.0);
                let left = round(center - self.widths.half / 2.0).max(0.0);
                *piece = Piece {
                    left: round(left),
                    width: round(self.widths.half),
                };
            }
            for Piece { left, width } in pieces {
                let width = if look.fills_break && goes_on && is_one {
                    "100%".to_owned()
                } else {
                    format!("{width}px")
                };
                push(
                    text,
                    format_args!(
                        "<div class=\"cdr {class}\" style=\"left:{left}px;width:{width};\"></div>"
                    ),
                );
            }
        }
    }

    /// Draws a class once in each of its rows: `DedupOverlay`.
    fn draw_once_each(
        &self,
        class_of: impl Fn(&Look) -> Option<&str>,
        texts: &mut [String],
        draw: impl Fn(&mut String, &str),
    ) {
        let mut marks: Vec<(&str, usize, usize)> = self
            .decorations
            .iter()
            .filter_map(|mark| {
                Some((
                    class_of(&mark.look)?,
                    mark.range.start.line,
                    mark.range.end.line,
                ))
            })
            .collect();
        marks.sort_unstable();
        // The class drawn last, and the row after its last one.
        let mut before: Option<(&str, usize)> = None;
        for (class, first, last) in marks {
            let mut from = first.max(self.first);
            let last = last.min(self.last);
            let mut end = last;
            if let Some((_, drawn)) = before.filter(|(drawn, _)| *drawn == class) {
                from = from.max(drawn + 1);
                end = end.max(drawn);
            }
            before = Some((class, end));
            for row in from..=last {
                if let Some(text) = self.at(texts, row) {
                    draw(text, class);
                }
            }
        }
    }

    fn draw_numbers(&self, texts: &mut [String]) {
        // For rows of an even height, as these all are.
        let font = if self.is_linux { " lh-even" } else { "" };
        for (row, text) in (self.first..=self.last).zip(texts) {
            let place = self.rows.row(row);
            let mut classes = String::new();
            let marks = self.decorations.iter();
            let marks =
                marks.filter(|mark| (mark.range.start.line..=mark.range.end.line).contains(&row));
            for class in marks.filter_map(|mark| mark.look.number_class.as_deref()) {
                push(&mut classes, format_args!(" {class}"));
            }
            if place.index > 0 && classes.is_empty() {
                continue;
            }
            let is_last = row == self.rows.count();
            if self.is_linux
                && is_last
                && self.rows.last_column(self.text, row) == self.rows.first_column(row)
            {
                classes.push_str(" dimmed-line-number");
            }
            if place.line == self.current_line {
                classes.push_str(" active-line-number");
            }
            let number = if place.index == 0 {
                place.line.to_string()
            } else {
                String::new()
            };
            push(
                text,
                format_args!(
                    "<div class=\"line-numbers{font}{classes}\" style=\"left:{}px;width:{}px;\">{number}</div>",
                    self.widths.numbers_left, self.widths.numbers_width,
                ),
            );
        }
    }

    /// Draws what is behind and beside the rows in view.
    pub fn draw(&self, edges: &mut SelectionEdges, measure: &mut impl Measure) -> Overlays {
        let mut overlays = Overlays {
            content: vec![String::new(); self.count()],
            margin: vec![String::new(); self.count()],
        };
        self.draw_current_line(&mut overlays);
        let Overlays { content, margin } = &mut overlays;
        self.draw_selection(edges, measure, content);
        self.draw_guides(measure, content);
        self.draw_decorations(measure, content);
        for ((row, line), text) in (self.first..).zip(self.lines).zip(&mut *content) {
            if let Some(spaces) = &self.spaces {
                // Asked for one by one, because only a few of the characters are blanks with a sign.
                let measure = std::cell::RefCell::new(&mut *measure);
                let left = |offset: usize| self.left(row, offset + 1, *measure.borrow_mut());
                text.push_str(&draw_spaces(line, spaces, left));
            }
            if let Some(column) = self
                .wraps_at
                .filter(|_| self.shows_wrapping && line.goes_on)
            {
                push(
                    text,
                    format_args!(
                        "<div class=\"wwi\" style=\"left:{}px;height:{}px;\">\u{21a9}</div>",
                        as_float(column) * self.widths.half,
                        self.row_height,
                    ),
                );
            }
        }
        self.draw_once_each(
            |look| look.margin_class.as_deref(),
            margin,
            |text, class| {
                push(
                    text,
                    format_args!("<div class=\"cmdr {class}\" style=\"\"></div>"),
                );
            },
        );
        self.draw_once_each(
            |look| look.sign_class.as_deref(),
            margin,
            |text, class| {
                push(
                    text,
                    format_args!(
                        "<div class=\"cldr {class}\" style=\"left:{}px;width:{}px;\"></div>",
                        self.widths.signs_left, self.widths.signs_width,
                    ),
                );
            },
        );
        self.draw_numbers(margin);
        overlays
    }
}

fn push(text: &mut String, arguments: std::fmt::Arguments<'_>) {
    // Writing into a text cannot fail.
    text.write_fmt(arguments).ok();
}

fn touch(one: Range, other: Range) -> bool {
    one.start <= other.end && other.start <= one.end
}

const CORNER_WIDTH: f64 = 10.0;

/// `_createSelectionPiece`. `gaps` says whether a pixel is left free at the top and at the bottom.
fn draw_piece(
    text: &mut String,
    classes: std::fmt::Arguments<'_>,
    Piece { left, width }: Piece,
    gaps: [bool; 2],
) {
    let [top, bottom] = gaps.map(u8::from);
    push(
        text,
        format_args!(
            "<div class=\"cslr {classes}\" style=\"top:{top}px;bottom:{bottom}px;left:{left}px;width:{width}px;\"></div>"
        ),
    );
}

/// The first half of `_actualRenderOneSelection` for one piece.
fn draw_inner_corners(
    text: &mut String,
    Piece { left, width }: Piece,
    corners: Option<&SelectedRow>,
    gaps: [bool; 2],
) {
    let Some(SelectedRow { start, end, .. }) = corners else {
        return;
    };
    // An inner corner is a selected piece with the background over it, which leaves the corner.
    for (corners, left, side) in [
        (start, left - CORNER_WIDTH, "right"),
        (end, left + width, "left"),
    ] {
        let class = |is_there: bool, edge: &str| {
            if is_there {
                format!(" {edge}-{side}-radius")
            } else {
                String::new()
            }
        };
        let [top, bottom] = [corners.top, corners.bottom].map(|corner| corner == Corner::Inner);
        if top || bottom {
            let piece = Piece {
                left,
                width: CORNER_WIDTH,
            };
            draw_piece(text, format_args!("selected-text"), piece, gaps);
            let (top, bottom) = (class(top, "top"), class(bottom, "bottom"));
            draw_piece(
                text,
                format_args!("monaco-editor-background{top}{bottom}"),
                piece,
                gaps,
            );
        }
    }
}

/// The other half.
fn draw_selected(text: &mut String, piece: Piece, corners: Option<&SelectedRow>, gaps: [bool; 2]) {
    let Some(SelectedRow { start, end, .. }) = corners else {
        return draw_piece(text, format_args!("selected-text"), piece, gaps);
    };
    let mut classes = String::new();
    for (corner, class) in [
        (start.top, " top-left-radius"),
        (start.bottom, " bottom-left-radius"),
        (end.top, " top-right-radius"),
        (end.bottom, " bottom-right-radius"),
    ] {
        if corner == Corner::Outer {
            classes.push_str(class);
        }
    }
    draw_piece(text, format_args!("selected-text{classes}"), piece, gaps);
}
