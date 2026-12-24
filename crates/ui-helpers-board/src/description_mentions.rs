//! `@path` mentions in a description field.
//!
//! Every place in a text counts UTF-16 units, because the page's text fields count their cursor that way.

use serde::Serialize;

use crate::js;

/// A mention the cursor stands in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DescriptionMentionTrigger {
    /// What is typed after the `@`.
    pub query: String,
    /// Where the `@` is.
    pub range_start: usize,
    /// Where the cursor is.
    pub range_end: usize,
}

fn is_word_break(unit: u16) -> bool {
    [' ', '\n', '\t', '\r'].map(|space| space as u16).contains(&unit)
}

/// The mention that ends at the cursor, or `None` with a selection or outside one.
#[must_use]
pub fn detect_description_mention_trigger(
    text: &str,
    selection_start: usize,
    selection_end: usize,
) -> Option<DescriptionMentionTrigger> {
    if selection_start != selection_end {
        return None;
    }
    let units: Vec<u16> = text.encode_utf16().collect();
    let cursor = selection_start.min(units.len());
    let before = &units[..cursor];
    let token_start = before
        .iter()
        .rposition(|unit| is_word_break(*unit))
        .map_or(0, |space| space + 1);
    let query = before[token_start..].strip_prefix(&[u16::from(b'@')])?;
    Some(DescriptionMentionTrigger {
        query: String::from_utf16_lossy(query),
        range_start: token_start,
        range_end: cursor,
    })
}

/// A field's text after an edit, and where its cursor goes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EditedDescription {
    pub text: String,
    pub cursor: usize,
}

/// Puts `replacement` in place of a range.
#[must_use]
pub fn replace_description_range(
    text: &str,
    range_start: usize,
    range_end: usize,
    replacement: &str,
) -> EditedDescription {
    let length = js::length(text);
    let start = range_start.min(length);
    let end = range_end.min(length).max(start);
    EditedDescription {
        text: js::slice(text, 0, start) + replacement + &js::slice(text, end, length),
        cursor: start + js::length(replacement),
    }
}

/// The end of the range to replace, one further when the replacement brings a space and one is there already.
#[must_use]
pub fn extend_description_mention_range_for_trailing_space(
    text: &str,
    range_end: usize,
    replacement: &str,
) -> usize {
    let space_follows = text.encode_utf16().nth(range_end) == Some(u16::from(b' '));
    range_end + usize::from(replacement.ends_with(' ') && space_follows)
}

/// The last part of a path with forward slashes.
#[must_use]
pub fn basename_of_mention_path(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}
