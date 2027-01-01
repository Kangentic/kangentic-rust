//! The design guide inside a message to an agent, between tags of its own.

use super::design_guide_version::design_guide_version;
use crate::js;

const GUIDE_OPEN: &str = "<design_guide>";
const GUIDE_CLOSE: &str = "</design_guide>";
/// The line ahead of the guide in its block.
pub const GUIDE_REPLACES: &str = "This guide replaces any design guide you were given before it.";
const TAG_NAME: &str = "design_guide";
/// What the line begins with that says which text a copy is.
const VERSION_LINE: &str = "Guide version: ";

/// `/<(?=\/?design_guide\b)/gi`: whether the text after a `<` makes it one of the guide's tags.
fn is_tag(after: &str) -> bool {
    let name = after.strip_prefix('/').unwrap_or(after);
    let Some((head, rest)) = name.split_at_checked(TAG_NAME.len()) else {
        return false;
    };
    let is_word = |next: char| next.is_ascii_alphanumeric() || next == '_';
    head.eq_ignore_ascii_case(TAG_NAME) && !rest.starts_with(is_word)
}

/// The guide after the line with its version. A block from before there was one has no such line.
fn without_version_line(guide: &str) -> &str {
    let after = guide
        .strip_prefix(VERSION_LINE)
        .and_then(|rest| rest.split_once('\n'));
    let is_digit = |byte: u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
    match after {
        Some((version, after)) if version.len() == 8 && version.bytes().all(is_digit) => after,
        _ => guide,
    }
}

/// The lines of the block. A tag of the guide's own name inside the guide is escaped. The version is of the guide
/// itself, and not of the escaped text.
#[must_use]
pub fn design_guide_block_lines(guide: &str) -> [String; 5] {
    let mut body = String::new();
    for (index, piece) in js::trim(guide).split('<').enumerate() {
        if index > 0 {
            body.push_str(if is_tag(piece) { "&lt;" } else { "<" });
        }
        body.push_str(piece);
    }
    [
        GUIDE_OPEN.to_owned(),
        GUIDE_REPLACES.to_owned(),
        format!("{VERSION_LINE}{}", design_guide_version(guide)),
        body,
        GUIDE_CLOSE.to_owned(),
    ]
}

#[must_use]
pub fn design_guide_block(guide: &str) -> String {
    design_guide_block_lines(guide).join("\n")
}

/// The first line of every block, with the guide after it.
fn opening() -> String {
    format!("{GUIDE_OPEN}\n{GUIDE_REPLACES}\n")
}

/// Where each whole block in a text starts and ends.
fn blocks(text: &str) -> Vec<(usize, usize)> {
    let opening = opening();
    let closing = format!("\n{GUIDE_CLOSE}");
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(start) = text[from..].find(&opening).map(|at| from + at) {
        let guide_start = start + opening.len();
        let Some(end) = text[guide_start..].find(&closing) else {
            break;
        };
        from = guide_start + end + closing.len();
        found.push((start, from));
    }
    found
}

/// The texts with one guide among them: the newest, where the first stood.
#[must_use]
pub fn with_one_guide(texts: &[String]) -> Vec<String> {
    let newest = texts.iter().rev().find_map(|text| {
        let (start, end) = blocks(text).pop()?;
        Some(&text[start..end])
    });
    let Some(newest) = newest else {
        return texts.to_vec();
    };
    let mut placed = false;
    let mut with_one = |text: &String| {
        let mut kept = String::new();
        let mut from = 0;
        for (start, end) in blocks(text) {
            let line_end = if text[end..].starts_with('\n') {
                "\n"
            } else {
                ""
            };
            kept.push_str(&text[from..start]);
            if !placed {
                placed = true;
                kept.push_str(newest);
                kept.push_str(line_end);
            }
            from = end + line_end.len();
        }
        kept.push_str(&text[from..]);
        kept
    };
    texts.iter().map(&mut with_one).collect()
}

/// The last guide a text carries, whatever its line endings. The line with its version is not part of it.
#[must_use]
pub fn guide_in_text(text: &str) -> Option<String> {
    if !text.contains(GUIDE_OPEN) {
        return None;
    }
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let opening = opening();
    let guide_start = normalized.rfind(&opening)? + opening.len();
    let rest = &normalized[guide_start..];
    let guide = &rest[..rest.find(&format!("\n{GUIDE_CLOSE}"))?];
    let guide = js::trim(without_version_line(guide));
    (!guide.is_empty()).then(|| guide.to_owned())
}
