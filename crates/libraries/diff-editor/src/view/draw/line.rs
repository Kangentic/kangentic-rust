//! The markup of one shown line, and where each of its characters is in it. A port of `viewLineRenderer.js` and
//! `lineDecorations.js`.
//!
//! The dots of spaces and the arrows of tabs are a drawing on top of the line (`spaces.rs`). Only the deleted lines of
//! an inline view have them in the line itself.

use std::rc::Rc;

use crate::tokens::TokenStyle;
use crate::view::text::characters::{
    SPACE, TAB, first_not_blank, has_right_to_left, is_basic_ascii, is_blank, is_control,
    is_full_width, is_high_surrogate, last_not_blank,
};

/// A span longer than this makes the browser slow at telling where its characters are.
const LONG_SPAN: usize = 50;

const NO_BREAK_SPACE: u16 = 0xA0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DecorationKind {
    /// Something drawn before a character, by the class alone.
    Before,
    After,
    Regular,
    AffectingLetterSpacing,
}

/// A class on a piece of a shown line, in UTF-16 units from its start.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LineDecoration {
    pub start: usize,
    pub end: usize,
    // The order of the fields is the order monaco sorts by.
    pub kind: DecorationKind,
    pub class: Rc<str>,
}

/// How blanks at the ends of a line, and more than one in a row, are shown in the line itself: `renderWhitespace:
/// 'boundary'`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpaceSigns {
    /// The character for a space.
    pub dot: u16,
    /// Whether a tab one column wide gets the narrow arrow.
    pub half_arrow: bool,
    /// Whether each blank is a span, because the dot is not as wide as a space.
    pub each_by_itself: bool,
    /// The width of a space in pixels, in a font whose characters have many widths. The blanks of each indent are then a
    /// span that is as wide as they are.
    pub space_width: Option<f64>,
}

/// What a line is drawn from.
#[derive(Clone, Debug)]
pub struct LineInput<'line> {
    pub text: &'line [u16],
    /// Where each token ends, and how it looks.
    pub tokens: &'line [(usize, TokenStyle)],
    pub decorations: Vec<LineDecoration>,
    /// How much of the start is the indent of a wrapped line, which has no color.
    pub indent: usize,
    pub tab_size: usize,
    pub start_visible_column: f64,
    /// `stopRenderingLineAfter`
    pub longest: Option<usize>,
    /// Whether characters that are not seen are shown by a sign.
    pub shows_control_characters: bool,
    pub space_signs: Option<SpaceSigns>,
    /// Whether a long piece is only cut after a space.
    pub keeps_words: bool,
}

/// Whether something that is not text stands in a drawn line. Then its places have to be read from the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Foreign {
    pub before: bool,
    pub after: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrawnLine {
    pub html: String,
    pub places: Places,
    pub foreign: Foreign,
}

/// Where a character is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    /// Which span of the line.
    pub part: usize,
    /// Which character of the span.
    pub character: usize,
}

/// The place of each character and of the end of a line: `CharacterMapping`. A line with no text has none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Places {
    places: Vec<Place>,
    /// How many columns come before each.
    columns: Vec<usize>,
}

impl Places {
    #[must_use]
    pub fn all(&self) -> (&[Place], &[usize]) {
        (&self.places, &self.columns)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.places.is_empty()
    }

    /// How many characters wide the line is before a UTF-16 offset.
    #[must_use]
    pub fn columns_before(&self, offset: usize) -> usize {
        self.columns
            .get(offset)
            .or(self.columns.last())
            .copied()
            .unwrap_or(0)
    }

    /// Where the character at a UTF-16 offset is drawn.
    #[must_use]
    pub fn at(&self, offset: usize) -> Place {
        self.places
            .get(offset)
            .or(self.places.last())
            .copied()
            .unwrap_or_default()
    }

    /// The offset of the character nearest to a place in the page: `getColumn`. `part_length` is the length of the
    /// text in that span.
    #[must_use]
    pub fn offset_of(&self, place: Place, part_length: usize) -> usize {
        let (mut low, mut high) = (0, self.places.len().saturating_sub(1));
        while low + 1 < high {
            let middle = usize::midpoint(low, high);
            match self.places[middle].cmp(&place) {
                std::cmp::Ordering::Equal => return middle,
                std::cmp::Ordering::Greater => high = middle,
                std::cmp::Ordering::Less => low = middle,
            }
        }
        if low == high || self.places[low] == place {
            return low;
        }
        if self.places[high] == place {
            return high;
        }
        let end = if self.places[low].part == self.places[high].part {
            self.places[high].character
        } else {
            part_length
        };
        // Twice the place against both ends, so that nothing falls below zero.
        if 2 * place.character <= end + self.places[low].character {
            low
        } else {
            high
        }
    }
}

/// A span to be: `LinePart`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Part {
    end: usize,
    class: String,
    is_after: bool,
    right_to_left: bool,
    is_blank: bool,
}

impl Part {
    /// Text with nothing special about it but its class.
    fn plain(end: usize, class: &str) -> Self {
        Self {
            end,
            class: class.to_owned(),
            is_after: false,
            right_to_left: false,
            is_blank: false,
        }
    }

    fn ending_at(&self, end: usize) -> Self {
        Self {
            end,
            ..self.clone()
        }
    }
}

/// A piece of a line with the classes of all decorations over it.
struct Segment {
    start: usize,
    end: usize,
    class: String,
    is_after: bool,
}

/// `LineDecorationsNormalizer`: decorations that overlap become pieces side by side. An empty one becomes a piece of
/// no length.
fn side_by_side(text: &[u16], decorations: &[LineDecoration]) -> Vec<Segment> {
    // Each open decoration with where it ends, the one that ends first in front.
    let mut open: Vec<(usize, &str, bool)> = Vec::new();
    let mut segments = Vec::new();
    let mut from = 0;
    let close_before = |open: &mut Vec<(usize, &str, bool)>,
                        limit: usize,
                        mut from: usize,
                        segments: &mut Vec<Segment>| {
        let segment = |open: &[(usize, &str, bool)], start, end| Segment {
            start,
            end,
            class: open
                .iter()
                .map(|(_, class, _)| *class)
                .collect::<Vec<_>>()
                .join(" "),
            is_after: open.iter().any(|(.., is_after)| *is_after),
        };
        while let Some((end, ..)) = open.first().copied().filter(|(end, ..)| *end <= limit) {
            segments.push(segment(open, from, end));
            from = end;
            open.retain(|(other, ..)| *other != end);
        }
        if !open.is_empty() && from < limit {
            segments.push(segment(open, from, limit));
            from = limit;
        }
        from
    };
    // Half of a pair of units is no place to cut.
    let whole = |offset: usize| {
        let is_cut = offset > 0
            && text
                .get(offset - 1)
                .is_some_and(|unit| is_high_surrogate(*unit));
        offset - usize::from(is_cut)
    };
    for decoration in decorations {
        let (start, end) = (whole(decoration.start), whole(decoration.end));
        from = close_before(&mut open, start, from, &mut segments);
        if open.is_empty() {
            from = start;
        }
        let place = open
            .iter()
            .position(|(other, ..)| *other >= end)
            .filter(|_| open.last().is_some_and(|(last, ..)| *last > end))
            .unwrap_or(open.len());
        open.insert(
            place,
            (
                end,
                &decoration.class,
                decoration.kind == DecorationKind::After,
            ),
        );
    }
    close_before(&mut open, usize::MAX, from, &mut segments);
    segments
}

/// `_applyInlineDecorations`
fn with_decorations(text: &[u16], parts: Vec<Part>, decorations: &[LineDecoration]) -> Vec<Part> {
    let segments = side_by_side(text, decorations);
    let mut result = Vec::with_capacity(parts.len() + segments.len());
    let (mut next, mut done) = (0, 0);
    for part in parts {
        while let Some(segment) = segments
            .get(next)
            .filter(|segment| segment.start < part.end)
        {
            if segment.start > done {
                done = segment.start;
                result.push(part.ending_at(done));
            }
            done = segment.end.min(part.end);
            result.push(Part {
                end: done,
                class: format!("{} {}", part.class, segment.class),
                is_after: segment.is_after,
                ..part
            });
            if segment.end > part.end {
                // The rest of it is on the next part.
                break;
            }
            next += 1;
        }
        if part.end > done {
            done = part.end;
            result.push(part);
        }
    }
    let at_end = segments[next..]
        .iter()
        .take_while(|segment| segment.start == done);
    result.extend(at_end.map(|segment| Part {
        is_after: segment.is_after,
        ..Part::plain(done, &segment.class)
    }));
    result
}

/// `transformAndRemoveOverflowing`
fn parts_of(input: &LineInput<'_>, length: usize, right_to_left: bool) -> Vec<Part> {
    let mut parts = Vec::with_capacity(input.tokens.len() + 1);
    let mut start = input.indent;
    if start > 0 {
        parts.push(Part::plain(start, ""));
    }
    for (end, style) in input.tokens {
        if *end <= input.indent {
            continue;
        }
        let end = (*end).min(length);
        parts.push(Part {
            right_to_left: right_to_left && has_right_to_left(&input.text[start..end]),
            ..Part::plain(end, &style.class_name())
        });
        start = end;
        if end >= length {
            break;
        }
    }
    parts
}

/// `extractControlCharacters`
fn with_control_characters(text: &[u16], parts: Vec<Part>) -> Vec<Part> {
    let mut result: Vec<Part> = Vec::with_capacity(parts.len());
    let mut offset = 0;
    let mut done = 0;
    for part in parts {
        while offset < part.end {
            if is_control(text[offset]) {
                if offset > done {
                    result.push(part.ending_at(offset));
                }
                done = offset + 1;
                result.push(Part::plain(done, "mtkcontrol"));
            }
            offset += 1;
        }
        if offset > done {
            done = part.end;
            result.push(part);
        }
    }
    result
}

/// `_applyRenderWhitespace`
fn with_blanks(
    input: &LineInput<'_>,
    signs: SpaceSigns,
    parts: &[Part],
    length: usize,
) -> Vec<Part> {
    let text = input.text;
    let first = first_not_blank(text).unwrap_or(length);
    let last = last_not_blank(text).unwrap_or(length);
    let mut result: Vec<Part> = Vec::with_capacity(parts.len());
    let blanks_to = |result: &mut Vec<Part>, end: usize| {
        let blank = |end| Part {
            is_blank: true,
            ..Part::plain(end, "mtkw")
        };
        if signs.each_by_itself {
            let done = result.last().map_or(input.indent, |part| part.end);
            result.extend((done + 1..=end).map(blank));
        } else {
            result.push(blank(end));
        }
    };
    let (mut index, mut was_blank) = (0, false);
    // How far the piece at hand has come in the indent it is in.
    let mut in_indent = whole(input.start_visible_column) % input.tab_size;
    for offset in input.indent..length {
        let unit = text[offset];
        let is_outside = offset < first || offset > last;
        let is_blank = if is_outside || unit == TAB {
            true
        } else {
            unit == SPACE
                && (was_blank
                    || text[offset + 1..length]
                        .first()
                        .copied()
                        .is_some_and(is_blank))
        };
        // Text from right to left breaks when it is cut.
        let is_blank = is_blank && (is_outside || !parts[index].right_to_left);
        if was_blank {
            let is_next_indent = signs.space_width.is_some() && in_indent >= input.tab_size;
            if !is_blank || is_next_indent {
                blanks_to(&mut result, offset);
                in_indent %= input.tab_size;
            }
        } else if offset == parts[index].end || (is_blank && offset > input.indent) {
            result.push(parts[index].ending_at(offset));
            in_indent %= input.tab_size;
        }
        in_indent = match unit {
            TAB => input.tab_size,
            _ => in_indent + 1 + usize::from(is_full_width(unit)),
        };
        was_blank = is_blank;
        while offset == parts[index].end && index + 1 < parts.len() {
            index += 1;
        }
    }
    if was_blank {
        blanks_to(&mut result, length);
    } else {
        result.push(parts[index].ending_at(length));
    }
    result
}

/// `splitLargeTokens`
fn with_short_spans(text: &[u16], parts: Vec<Part>, only_at_spaces: bool) -> Vec<Part> {
    let mut result = Vec::with_capacity(parts.len());
    let mut start = 0;
    for part in parts {
        let end = part.end;
        if end > start + LONG_SPAN {
            if only_at_spaces {
                let mut last_space = None;
                let mut piece_start = start;
                for (offset, unit) in text.iter().enumerate().take(end).skip(start) {
                    if *unit == SPACE {
                        last_space = Some(offset);
                    }
                    if let Some(space) = last_space
                        && offset - piece_start >= LONG_SPAN
                    {
                        piece_start = space + 1;
                        result.push(part.ending_at(piece_start));
                        last_space = None;
                    }
                }
                if piece_start == end {
                    start = end;
                    continue;
                }
            } else {
                let ends = (start + LONG_SPAN..end).step_by(LONG_SPAN);
                result.extend(ends.map(|end| part.ending_at(end)));
            }
        }
        result.push(part);
        start = end;
    }
    result
}

/// `splitLeadingWhitespaceFromRTL`
fn with_leading_blanks_apart(text: &[u16], mut parts: Vec<Part>) -> Vec<Part> {
    let Some(first) = parts.first().filter(|first| first.right_to_left) else {
        return parts;
    };
    let blanks = text[..first.end]
        .iter()
        .position(|unit| !is_blank(*unit))
        .unwrap_or(0);
    if blanks > 0 {
        let mut leading = first.ending_at(blanks);
        leading.right_to_left = false;
        parts.insert(0, leading);
    }
    parts
}

fn push_text(html: &mut Vec<u16>, text: &str) {
    html.extend(text.encode_utf16());
}

/// `renderViewLine`
#[must_use]
pub fn draw_line(mut input: LineInput<'_>) -> DrawnLine {
    input.decorations.sort();
    let mut foreign = Foreign::default();
    for decoration in &input.decorations {
        match decoration.kind {
            DecorationKind::After => foreign.after = true,
            DecorationKind::Before | DecorationKind::AffectingLetterSpacing => {
                foreign.before = true;
            }
            DecorationKind::Regular => {}
        }
    }
    if input.text.is_empty() {
        return draw_empty_line(&input.decorations);
    }
    let length = input
        .longest
        .map_or(input.text.len(), |longest| longest.min(input.text.len()));
    let is_ascii = is_basic_ascii(input.text);
    let right_to_left = !is_ascii && has_right_to_left(input.text);
    let mut parts = parts_of(&input, length, right_to_left);
    if input.shows_control_characters && !is_ascii {
        parts = with_control_characters(input.text, parts);
    }
    if let Some(signs) = input.space_signs {
        parts = with_blanks(&input, signs, &parts, length);
    }
    if !input.decorations.is_empty() {
        parts = with_decorations(input.text, parts, &input.decorations);
    }
    parts = if right_to_left {
        // Text from right to left breaks when it is cut.
        with_leading_blanks_apart(input.text, parts)
    } else {
        with_short_spans(input.text, parts, !is_ascii || input.keeps_words)
    };
    let mut writer = Writer {
        input: &input,
        has_foreign: foreign.before || foreign.after,
        html: Vec::with_capacity(length * 4),
        places: Places {
            places: vec![Place::default(); length + 1],
            columns: vec![0; length + 1],
        },
        offset: 0,
        visible_column: input.start_visible_column,
        columns: 0.0,
    };
    writer.write(&parts, length);
    if length < input.text.len() {
        let count = input.text.len() - length;
        push_text(
            &mut writer.html,
            &format!(
                "<span class=\"mtkoverflow\">Show more ({})</span>",
                size_of(count)
            ),
        );
    }
    push_text(&mut writer.html, "</span>");
    DrawnLine {
        html: String::from_utf16_lossy(&writer.html),
        places: writer.places,
        foreign,
    }
}

/// How many columns a drawn text takes, without drawing it.
#[must_use]
pub(crate) fn columns_of(text: &[u16], tab_size: usize, shows_control_characters: bool) -> usize {
    if text.iter().all(|unit| matches!(unit, 0x20..=0x7E)) {
        return text.len();
    }
    text.iter().fold(0, |columns, unit| {
        columns
            + match *unit {
                TAB => tab_size - columns % tab_size,
                0..=31 | 127 => 1,
                unit if shows_control_characters && is_control(unit) => 8,
                unit if is_full_width(unit) => 2,
                _ => 1,
            }
    })
}

fn draw_empty_line(decorations: &[LineDecoration]) -> DrawnLine {
    if decorations.is_empty() {
        return DrawnLine {
            html: "<span><span></span></span>".to_owned(),
            places: Places::default(),
            foreign: Foreign::default(),
        };
    }
    let mut html = "<span>".to_owned();
    let mut foreign = Foreign::default();
    let mut before = 0;
    for decoration in decorations {
        match decoration.kind {
            DecorationKind::Before => {
                foreign.before = true;
                before += 1;
            }
            DecorationKind::After => foreign.after = true,
            DecorationKind::AffectingLetterSpacing | DecorationKind::Regular => continue,
        }
        html.push_str(&format!("<span class=\"{}\"></span>", decoration.class));
    }
    html.push_str("</span>");
    DrawnLine {
        html,
        places: Places {
            places: vec![Place {
                part: before,
                character: 0,
            }],
            columns: vec![0],
        },
        foreign,
    }
}

/// `renderOverflowingCharCount`. Monaco's own words, which no language of the app changes.
fn size_of(count: usize) -> String {
    const KILOBYTE: f64 = 1024.0;
    let size = crate::view::text::wrap::as_float(count);
    if size < KILOBYTE {
        format!("{count} chars")
    } else if size < KILOBYTE * KILOBYTE {
        format!(
            "{} KB",
            kangentic_shared_domain::js::to_fixed(size / KILOBYTE, 1)
        )
    } else {
        let size = size / KILOBYTE / KILOBYTE;
        format!("{} MB", kangentic_shared_domain::js::to_fixed(size, 1))
    }
}

struct Writer<'input> {
    input: &'input LineInput<'input>,
    has_foreign: bool,
    html: Vec<u16>,
    places: Places,
    offset: usize,
    visible_column: f64,
    columns: f64,
}

/// `value | 0`, for a count of columns.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a count of columns, and the original cuts it too"
)]
fn whole(value: f64) -> usize {
    value as usize
}

impl Writer<'_> {
    fn set_place(&mut self, offset: usize, part: usize, character: f64) {
        self.places.places[offset] = Place {
            part,
            character: whole(character),
        };
        self.places.columns[offset] = whole(self.columns);
    }

    /// `_renderLine`
    fn write(&mut self, parts: &[Part], length: usize) {
        push_text(&mut self.html, "<span>");
        // Empty parts drawn after a character do not hold the next one.
        let mut displaced = 0;
        let mut end_is_known = false;
        let mut character = 0.0;
        for (index, part) in parts.iter().enumerate() {
            let is_empty_after = self.offset == part.end && part.is_after;
            character = 0.0;
            push_text(&mut self.html, "<span ");
            if part.right_to_left {
                push_text(&mut self.html, "style=\"unicode-bidi:isolate\" ");
            }
            push_text(&mut self.html, "class=\"");
            if let Some(width) = self.width_of(part) {
                push_text(&mut self.html, "mtkz\" style=\"width:");
                push_text(&mut self.html, &format!("{width}px"));
            } else {
                push_text(&mut self.html, &part.class);
            }
            push_text(&mut self.html, "\">");
            while self.offset < part.end {
                self.set_place(self.offset, index - displaced, character);
                displaced = 0;
                let unit = self.input.text[self.offset];
                let (written, columns) = match self.input.space_signs {
                    Some(signs) if part.is_blank => self.write_blank(unit, signs),
                    _ => self.write_unit(unit),
                };
                character += written;
                self.columns += columns;
                if self.offset >= self.input.indent {
                    self.visible_column += columns;
                }
                self.offset += 1;
            }
            displaced = if is_empty_after { displaced + 1 } else { 0 };
            if self.offset >= length && !end_is_known && part.is_after {
                end_is_known = true;
                self.set_place(self.offset, index, character);
            }
            push_text(&mut self.html, "</span>");
        }
        if !end_is_known {
            self.set_place(length, parts.len().saturating_sub(1), character);
        }
    }

    /// How wide a span of blanks is made, where the signs in it are not as wide as the blanks.
    fn width_of(&self, part: &Part) -> Option<f64> {
        let space_width = self.input.space_signs?.space_width?;
        if !part.is_blank || (self.has_foreign && part.class != "mtkw") {
            return None;
        }
        let mut column = self.visible_column;
        let mut columns = 0.0;
        for offset in self.offset..part.end {
            let width = if self.input.text[offset] == TAB {
                self.columns_of_tab_at(column).trunc()
            } else {
                1.0
            };
            columns += width;
            if offset >= self.input.indent {
                column += width;
            }
        }
        Some(space_width * columns)
    }

    fn columns_of_tab(&self) -> f64 {
        self.columns_of_tab_at(self.visible_column)
    }

    fn columns_of_tab_at(&self, column: f64) -> f64 {
        #[expect(clippy::cast_precision_loss, reason = "a tab size is at most 8")]
        let tab_size = self.input.tab_size as f64;
        tab_size - column % tab_size
    }

    /// The sign for a space or a tab.
    fn write_blank(&mut self, unit: u16, signs: SpaceSigns) -> (f64, f64) {
        const ARROW: u16 = 0x2192;
        const HALF_ARROW: u16 = 0xFFEB;
        const NON_JOINER: u16 = 0x200C;
        if unit != TAB {
            self.html.extend([signs.dot, NON_JOINER]);
            return (2.0, 1.0);
        }
        let columns = self.columns_of_tab().trunc();
        self.html.push(if signs.half_arrow && columns <= 1.0 {
            HALF_ARROW
        } else {
            ARROW
        });
        let rest = whole(columns).saturating_sub(1);
        self.html.extend(std::iter::repeat_n(NO_BREAK_SPACE, rest));
        (columns, columns)
    }

    /// Writes one unit, and gives how many characters that made and how many columns they take.
    fn write_unit(&mut self, unit: u16) -> (f64, f64) {
        const CONTROL_PICTURES: u16 = 0x2400;
        const REPLACEMENT: u16 = 0xFFFD;
        let shows_control = self.input.shows_control_characters;
        let columns = self.columns_of_tab();
        let html = &mut self.html;
        match unit {
            TAB => {
                html.extend(std::iter::repeat_n(NO_BREAK_SPACE, whole(columns)));
                return (columns, columns);
            }
            SPACE => html.push(NO_BREAK_SPACE),
            0x3C => push_text(html, "&lt;"),
            0x3E => push_text(html, "&gt;"),
            0x26 => push_text(html, "&amp;"),
            0 if !shows_control => push_text(html, "&#00;"),
            0xFEFF | 0x2028 | 0x2029 | 0x85 => html.push(REPLACEMENT),
            0..=31 if shows_control => html.push(CONTROL_PICTURES + unit),
            127 if shows_control => html.push(CONTROL_PICTURES + 0x21),
            _ if shows_control && is_control(unit) => {
                push_text(html, &format!("[U+{unit:04X}]"));
                return (8.0, 8.0);
            }
            _ => html.push(unit),
        }
        (1.0, if is_full_width(unit) { 2.0 } else { 1.0 })
    }
}
