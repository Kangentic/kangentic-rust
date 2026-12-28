//! The last few lines an agent wrote above its cursor, for the Agent Monitor's cards.

use std::borrow::Cow;

use kangentic_shared_domain::js::{length, trim, trim_end};

/// The most lines a card draws.
pub const PEEK_LINE_COUNT: usize = 4;
pub const PEEK_MAX_LINE_LENGTH: usize = 200;

/// Box drawing and block elements: borders and banner art.
const fn is_decorative_glyph(character: char) -> bool {
    matches!(character, '\u{2500}'..='\u{259F}')
}

/// Takes banner art off the front, and keeps the text beside it. Plain indentation stays.
fn strip_decorative_prefix(text: &str) -> &str {
    let remainder =
        text.trim_start_matches(|character| character == ' ' || is_decorative_glyph(character));
    let has_glyph = text[..text.len() - remainder.len()].contains(is_decorative_glyph);
    if has_glyph && !remainder.is_empty() {
        remainder
    } else {
        text
    }
}

/// The original checks the length in UTF-16 units and cuts in whole characters, so a line of emoji can
/// stay twice as long.
fn cap_line_length(text: &str) -> Cow<'_, str> {
    if length(text) <= PEEK_MAX_LINE_LENGTH {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(text.chars().take(PEEK_MAX_LINE_LENGTH).collect())
    }
}

fn is_decorative_line(text: &str) -> bool {
    trim(text)
        .chars()
        .all(|character| character == ' ' || is_decorative_glyph(character))
}

/// Walks up from the row above `cursor_row` to `floor_row`, and takes the first `count` rows with words in
/// them. The newest comes last. A row `read_line` does not have is skipped.
pub fn collect_peek_lines<Line: AsRef<str>>(
    read_line: impl Fn(usize) -> Option<Line>,
    cursor_row: usize,
    count: usize,
    floor_row: usize,
) -> Vec<String> {
    let mut collected: Vec<String> = (floor_row..cursor_row)
        .rev()
        .filter_map(read_line)
        .filter(|text| !is_decorative_line(text.as_ref()))
        .map(|text| cap_line_length(trim_end(strip_decorative_prefix(text.as_ref()))).into_owned())
        .take(count)
        .collect();
    collected.reverse();
    collected
}

/// [`collect_peek_lines`] over lines already read, from the first one.
#[must_use]
pub fn extract_peek_lines(lines: &[String], cursor_row: usize, count: usize) -> Vec<String> {
    collect_peek_lines(|row| lines.get(row), cursor_row.min(lines.len()), count, 0)
}
