//! Where a line of the text breaks into the lines that are shown, and what is written into it that is not in the text.
//! A port of `monospaceLineBreaksComputer.js`, `modelLineProjectionData.js` and `modelLineProjection.js`.

use std::rc::Rc;

use super::characters::{SPACE, TAB, first_not_blank, is_full_width, is_high_surrogate};
use super::line::{DecorationKind, LineDecoration};
use crate::tokens::TokenStyle;

/// Text shown in a line that is not in the file, such as the author before a line.
#[derive(Clone, Debug, PartialEq)]
pub struct Injected {
    /// The UTF-16 units of the line before it.
    pub offset: usize,
    pub text: Rc<[u16]>,
    pub class: Rc<str>,
    pub affects_letter_spacing: bool,
    /// How wide it is in pixels, when that is not what its characters say.
    pub width: Option<f64>,
}

/// The widths the wrapping reckons with, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharacterWidths {
    pub half: f64,
    pub full: f64,
}

/// How a line is broken. A line that is shown as it is has none.
#[derive(Clone, Debug, PartialEq)]
pub struct Breaks {
    injected: Vec<Injected>,
    /// Where each shown line ends, counted with the injected text.
    ends: Vec<usize>,
    /// How many columns come before each end.
    columns: Vec<f64>,
    /// How far every shown line after the first is moved in.
    indent: usize,
}

/// A place in the shown lines of one line: which of them, and the units before it there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ShownPlace {
    pub index: usize,
    pub offset: usize,
}

/// Which side of a break or of an injected text a place goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Either,
    /// Before an injected text. At a break it stays where it is.
    BeforeInjected,
    AfterInjected,
}

/// One shown line, with all that drawing it takes but the decorations of the text.
#[derive(Clone, Debug, PartialEq)]
pub struct ShownLine {
    pub text: Vec<u16>,
    /// Where each token ends, and how it looks.
    pub tokens: Vec<(usize, TokenStyle)>,
    /// The first column of the text itself. What comes before it is the indent of a wrapped line.
    pub first_column: usize,
    pub start_visible_column: f64,
    pub goes_on: bool,
    pub decorations: Vec<LineDecoration>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    None,
    BreakBefore,
    BreakAfter,
    Ideograph,
}

const BREAK_BEFORE: &str = "([{\u{2018}\u{201C}〈《「『【〔（［｛｢£¥＄￡￥+＋";
const BREAK_AFTER: &str = " \t})]?|/&.,;¢°′″‰℃、。｡､￠，．：；？！％・･ゝゞヽヾーァィゥェォッャュョヮヵヶぁぃぅぇぉっゃゅょゎゕゖㇰㇱㇲㇳㇴㇵㇶㇷㇸㇹㇺㇻㇼㇽㇾㇿ々〻ｧｨｩｪｫｬｭｮｯｰ\u{201D}〉》」』】〕）］｝｣";

fn class_of(unit: u16) -> Class {
    if matches!(unit, 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF) {
        return Class::Ideograph;
    }
    match char::from_u32(u32::from(unit)) {
        Some(character) if BREAK_AFTER.contains(character) => Class::BreakAfter,
        Some(character) if BREAK_BEFORE.contains(character) => Class::BreakBefore,
        _ => Class::None,
    }
}

/// No break after an opening bracket, and none before a full stop.
fn can_break(before: Class, unit: u16, class: Class) -> bool {
    unit != SPACE
        && ((before == Class::BreakAfter && class != Class::BreakAfter)
            || (before != Class::BreakBefore && class == Class::BreakBefore)
            || (before == Class::Ideograph && class != Class::BreakAfter)
            || (class == Class::Ideograph && before != Class::BreakBefore))
}

struct Widths {
    tab: f64,
    pixels: CharacterWidths,
}

impl Widths {
    /// How many columns a character takes, and how many pixels.
    fn of(&self, unit: u16, visible_column: f64) -> (f64, f64) {
        let CharacterWidths { half, full } = self.pixels;
        if unit == TAB {
            let columns = self.tab - visible_column % self.tab;
            return (columns, columns * half);
        }
        if is_full_width(unit) || unit < SPACE {
            return (full / half, full);
        }
        (1.0, half)
    }
}

/// `applyInjectedText`
fn with_injected(line: &[u16], injected: &[Injected]) -> Vec<u16> {
    let mut whole = Vec::with_capacity(line.len());
    let mut done = 0;
    for piece in injected {
        whole.extend_from_slice(&line[done..piece.offset]);
        whole.extend_from_slice(&piece.text);
        done = piece.offset;
    }
    whole.extend_from_slice(&line[done..]);
    whole
}

/// `computeWrappedTextIndentLength`, for `wrappingIndent: 'same'`.
fn indent_of(
    line: &[u16],
    first_wide: Option<usize>,
    tab_size: usize,
    column: usize,
    widths: CharacterWidths,
) -> usize {
    let blank = first_not_blank(line).unwrap_or(0);
    let blank = &line[..first_wide.map_or(blank, |first| first.min(blank))];
    let indent = blank.iter().fold(0, |indent, unit| {
        indent
            + if *unit == TAB {
                tab_size - indent % tab_size
            } else {
                1
            }
    });
    // An indent that leaves no room for a character is none.
    if as_float(indent) + widths.full / widths.half > as_float(column) {
        0
    } else {
        indent
    }
}

#[expect(clippy::cast_precision_loss, reason = "no line has 2^52 characters")]
pub(crate) fn as_float(count: usize) -> f64 {
    count as f64
}

impl Breaks {
    /// `createLineBreaks`. `column` is where a line has to break, or nothing when lines are not wrapped. `None` is
    /// for a line that is shown as it is.
    #[must_use]
    pub fn new(
        line: &[u16],
        injected: Vec<Injected>,
        tab_size: usize,
        column: Option<usize>,
        widths: CharacterWidths,
    ) -> Option<Self> {
        if injected.is_empty() && (column.is_none() || line.len() <= 1) {
            return None;
        }
        let text = with_injected(line, &injected);
        let (Some(column), true) = (column, text.len() > 1) else {
            return Some(Self {
                injected,
                ends: vec![text.len()],
                columns: Vec::new(),
                indent: 0,
            });
        };
        // The texts with a width of their own, which are never broken.
        let mut shift = 0;
        let mut wide = Vec::new();
        for piece in &injected {
            let start = piece.offset + shift;
            shift += piece.text.len();
            if let Some(width) = piece.width {
                wide.push((start..start + piece.text.len(), width));
            }
        }
        let first_wide = wide.first().map(|(range, _)| range.start);
        let indent = indent_of(&text, first_wide, tab_size, column, widths);
        let room = as_float(column - indent) * widths.half;
        let measure = Widths {
            tab: as_float(tab_size),
            pixels: widths,
        };
        let (mut ends, mut columns) = (Vec::new(), Vec::new());
        let mut limit = as_float(column) * widths.half;
        let columns_of = |range: std::ops::Range<usize>, visible_column: f64| {
            let whole = text[range].iter();
            whole.fold(visible_column, |column, unit| {
                column + measure.of(*unit, column).0
            }) - visible_column
        };
        let mut wide = wide.into_iter().peekable();
        let (mut before, mut visible_column, mut pixels, mut index);
        if let Some((range, width)) = wide.next_if(|(range, _)| range.start == 0) {
            before = Class::None;
            pixels = width;
            index = range.end;
            visible_column = columns_of(range, 0.0);
        } else {
            let mut first = text[0];
            (visible_column, pixels) = measure.of(first, 0.0);
            index = 1;
            if is_high_surrogate(first) {
                visible_column += 1.0;
                pixels += widths.half;
                first = text[1];
                index = 2;
            }
            before = class_of(first);
        }
        // Where the line can break, how many columns come before, and how many pixels.
        let mut possible = (0, 0.0, 0.0);
        while index < text.len() {
            let start = index;
            let mut unit = text[index];
            index += 1;
            let (class, (column_width, pixel_width)) =
                if let Some((range, width)) = wide.next_if(|(range, _)| range.start == start) {
                    unit = 0;
                    index = range.end;
                    (Class::None, (columns_of(range, visible_column), width))
                } else if is_high_surrogate(unit) {
                    index += 1;
                    (Class::None, (2.0, 2.0 * widths.half))
                } else {
                    (class_of(unit), measure.of(unit, visible_column))
                };
            if can_break(before, unit, class) {
                possible = (start, visible_column, pixels);
            }
            visible_column += column_width;
            pixels += pixel_width;
            if pixels > limit {
                if possible.0 == 0 || pixels - possible.2 > room {
                    possible = (start, visible_column - column_width, pixels - pixel_width);
                }
                if possible.0 > ends.last().copied().unwrap_or(0) {
                    ends.push(possible.0);
                    columns.push(possible.1);
                    limit = possible.2 + room;
                    possible.0 = 0;
                }
            }
            before = class;
        }
        if ends.is_empty() && injected.is_empty() {
            return None;
        }
        ends.push(text.len());
        columns.push(visible_column);
        Some(Self {
            injected,
            ends,
            columns,
            indent,
        })
    }

    #[must_use]
    pub fn injected(&self) -> &[Injected] {
        &self.injected
    }

    /// How many shown lines it makes.
    #[must_use]
    pub fn count(&self) -> usize {
        self.ends.len()
    }

    fn start(&self, index: usize) -> usize {
        index
            .checked_sub(1)
            .and_then(|before| self.ends.get(before))
            .copied()
            .unwrap_or(0)
    }

    fn end(&self, index: usize) -> usize {
        self.ends.get(index).copied().unwrap_or(0)
    }

    /// The first offset in a shown line that is not its indent.
    #[must_use]
    pub fn first_offset(&self, index: usize) -> usize {
        if index > 0 { self.indent } else { 0 }
    }

    /// The length of a shown line, its indent included.
    #[must_use]
    pub fn length(&self, index: usize) -> usize {
        self.end(index).saturating_sub(self.start(index)) + self.first_offset(index)
    }

    /// The offset in the line that a place in its shown lines stands for: `translateToInputOffset`.
    #[must_use]
    pub fn to_line(&self, place: ShownPlace) -> usize {
        let mut offset = self.with_injected_offset(place);
        for piece in &self.injected {
            if offset <= piece.offset {
                break;
            }
            offset = if offset < piece.offset + piece.text.len() {
                piece.offset
            } else {
                offset - piece.text.len()
            };
        }
        offset
    }

    fn with_injected_offset(&self, place: ShownPlace) -> usize {
        self.start(place.index) + place.offset.saturating_sub(self.first_offset(place.index))
    }

    /// Where an offset in the line is shown: `translateToOutputPosition`.
    #[must_use]
    pub fn to_shown(&self, offset: usize, side: Side) -> ShownPlace {
        let mut with_injected = offset;
        for piece in &self.injected {
            if offset < piece.offset || (side != Side::Right && offset == piece.offset) {
                break;
            }
            with_injected += piece.text.len();
        }
        self.place_of(with_injected, side)
    }

    fn place_of(&self, offset: usize, side: Side) -> ShownPlace {
        let last = self.ends.len() - 1;
        let index = self
            .ends
            .iter()
            .position(|end| {
                if side == Side::Left {
                    offset <= *end
                } else {
                    offset < *end
                }
            })
            .unwrap_or(last);
        ShownPlace {
            index,
            offset: offset - self.start(index) + self.first_offset(index),
        }
    }

    /// Moves a place out of an injected text, and to one side of a break: `normalizeOutputPosition`.
    #[must_use]
    pub fn settled(&self, place: ShownPlace, side: Side) -> ShownPlace {
        let offset = self.with_injected_offset(place);
        if let Some((start, end)) = self.injected_at(offset) {
            let moved = match side {
                Side::Either if offset == end.0 => end.0,
                Side::Either => start.0,
                Side::Left | Side::BeforeInjected => start.1,
                Side::Right | Side::AfterInjected => end.1,
            };
            if moved != offset {
                return self.place_of(moved, side);
            }
        }
        let ShownPlace { index, offset } = place;
        if side == Side::Left && index > 0 && offset == self.first_offset(index) {
            return ShownPlace {
                index: index - 1,
                offset: self.length(index - 1),
            };
        }
        if side == Side::Right && index + 1 < self.count() && offset == self.length(index) {
            return ShownPlace {
                index: index + 1,
                offset: self.first_offset(index + 1),
            };
        }
        place
    }

    /// The injected text at an offset that counts injected text: where it starts and ends, each by itself and
    /// together with the ones that touch it.
    fn injected_at(&self, offset: usize) -> Option<((usize, usize), (usize, usize))> {
        let mut before = 0;
        for (index, piece) in self.injected.iter().enumerate() {
            let start = piece.offset + before;
            let end = start + piece.text.len();
            if start > offset {
                return None;
            }
            if offset <= end {
                let same = |other: &&Injected| other.offset == piece.offset;
                let length = |pieces: &mut dyn Iterator<Item = &Injected>| -> usize {
                    pieces.map(|piece| piece.text.len()).sum()
                };
                let earlier = length(&mut self.injected[..index].iter().rev().take_while(same));
                let later = length(&mut self.injected[index + 1..].iter().take_while(same));
                return Some(((start, start - earlier), (end, end + later)));
            }
            before += piece.text.len();
        }
        None
    }

    /// Whether a place in a shown line lies on injected text: `getInjectedTextAt`.
    #[must_use]
    pub fn is_injected(&self, place: ShownPlace) -> bool {
        self.injected_at(self.with_injected_offset(place)).is_some()
    }

    /// The characters of a shown line, its indent and the injected texts included.
    #[must_use]
    pub fn shown_text(&self, line: &[u16], index: usize) -> Vec<u16> {
        let mut text = vec![SPACE; self.first_offset(index)];
        text.extend_from_slice(
            &with_injected(line, &self.injected)[self.start(index)..self.end(index)],
        );
        text
    }

    /// One of the shown lines: `getViewLineData`.
    #[must_use]
    pub fn shown_line(
        &self,
        line: &[u16],
        tokens: &[(usize, TokenStyle)],
        index: usize,
    ) -> ShownLine {
        let (start, end) = (self.start(index), self.end(index));
        let first = self.first_offset(index);
        ShownLine {
            text: self.shown_text(line, index),
            tokens: self.shown_tokens(tokens, start, end, first),
            first_column: first + 1,
            start_visible_column: index
                .checked_sub(1)
                .and_then(|before| self.columns.get(before))
                .copied()
                .unwrap_or(0.0),
            goes_on: index + 1 < self.count(),
            decorations: self.injected_decorations(start, end, first),
        }
    }

    /// The tokens from `start` to `end`, counted with the injected text, moved in by `indent`.
    fn shown_tokens(
        &self,
        tokens: &[(usize, TokenStyle)],
        start: usize,
        end: usize,
        indent: usize,
    ) -> Vec<(usize, TokenStyle)> {
        let mut all = Vec::with_capacity(tokens.len() + self.injected.len());
        let (mut added, mut done) = (0, 0);
        let mut injected = self.injected.iter().peekable();
        for (token_end, style) in tokens {
            while let Some(piece) = injected.next_if(|piece| piece.offset < *token_end) {
                if piece.offset > done {
                    all.push((piece.offset + added, *style));
                    done = piece.offset;
                }
                added += piece.text.len();
                all.push((piece.offset + added, TokenStyle::PLAIN));
            }
            all.push((token_end + added, *style));
            done = *token_end;
        }
        for piece in injected {
            added += piece.text.len();
            all.push((piece.offset + added, TokenStyle::PLAIN));
        }
        let last = all.len().saturating_sub(1);
        let first = all
            .iter()
            .position(|(token_end, _)| *token_end > start)
            .unwrap_or(last);
        let mut shown = Vec::new();
        let mut token_start = first
            .checked_sub(1)
            .and_then(|before| all.get(before))
            .map_or(0, |(token_end, _)| *token_end);
        for (token_end, style) in &all[first..] {
            if token_start >= end {
                break;
            }
            shown.push(((*token_end).min(end) - start + indent, *style));
            token_start = *token_end;
        }
        shown
    }

    /// The classes of the injected texts in one shown line: `InjectedTextInlineDecorationsComputer`.
    fn injected_decorations(&self, start: usize, end: usize, indent: usize) -> Vec<LineDecoration> {
        let mut decorations = Vec::new();
        let mut before = 0;
        for piece in &self.injected {
            let from = piece.offset + before;
            let to = from + piece.text.len();
            before += piece.text.len();
            if from > end || to <= start {
                continue;
            }
            let from = indent + from.saturating_sub(start);
            let to = indent + to.min(end) - start;
            if from != to {
                decorations.push(LineDecoration {
                    start: from,
                    end: to,
                    class: Rc::clone(&piece.class),
                    kind: if piece.affects_letter_spacing {
                        DecorationKind::AffectingLetterSpacing
                    } else {
                        DecorationKind::Regular
                    },
                });
            }
        }
        decorations
    }
}
