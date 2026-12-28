//! Tags and code blocks in a note: `markdown-text.ts`.

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::{Captures, Regex};

use super::js_pattern;
use crate::js::trim;

static INLINE_CODE: LazyLock<Regex> = LazyLock::new(|| js_pattern(r"`[^`\n]*`"));
static INLINE_TAG: LazyLock<Regex> = LazyLock::new(|| js_pattern(r"(?:^|\s)#([\p{L}\p{N}_/\-]+)"));

/// `text.split(/\r?\n/)`
pub(super) fn lines_of(text: &str) -> impl Iterator<Item = &str> {
    static LINE_END: LazyLock<Regex> = LazyLock::new(|| js_pattern(r"\r?\n"));
    LINE_END.split(text)
}

/// `codeLineMask`: which lines are in a code block, the fences around it included.
pub(super) fn code_line_mask(lines: &[&str]) -> Vec<bool> {
    static FENCE: LazyLock<Regex> = LazyLock::new(|| js_pattern(r"^\s*(`{3,}|~{3,})"));
    let mut open: Option<&str> = None;
    lines
        .iter()
        .map(|line| {
            let fence = FENCE
                .captures(line)
                .and_then(|found| found.get(1))
                .map(|fence| fence.as_str());
            match (fence, open) {
                (Some(_), None) => {
                    open = fence;
                    true
                }
                (Some(fence), Some(opened)) if fence.starts_with(opened) => {
                    open = None;
                    true
                }
                _ => open.is_some(),
            }
        })
        .collect()
}

/// `tagText`: the tag, unless it is only a number, such as an issue's.
fn tag_text(raw: &str) -> Option<&str> {
    let tag = raw.trim_end_matches('/');
    tag.contains(|character: char| !character.is_ascii_digit())
        .then_some(tag)
}

/// `inlineTags`: the tags in a line, except those in code.
pub(super) fn inline_tags(text: &str) -> Vec<String> {
    let text = INLINE_CODE.replace_all(text, " ");
    INLINE_TAG
        .captures_iter(&text)
        .filter_map(|found| tag_text(found.get(1)?.as_str()).map(str::to_owned))
        .collect()
}

/// `stripInlineTags`: the text without those tags.
pub(super) fn strip_inline_tags(text: &str) -> String {
    let without_tags = |text: &str| {
        let cut = INLINE_TAG.replace_all(text, |found: &Captures<'_>| {
            if tag_text(&found[1]).is_some() {
                " ".to_owned()
            } else {
                found[0].to_owned()
            }
        });
        cut.into_owned()
    };
    let (mut result, mut position) = (String::new(), 0);
    for code in INLINE_CODE.find_iter(text) {
        result.push_str(&without_tags(&text[position..code.start()]));
        result.push_str(code.as_str());
        position = code.end();
    }
    result + &without_tags(&text[position..])
}

/// `bodyTags`: the tags of a whole note.
pub(super) fn body_tags(body: &str) -> Vec<String> {
    let lines: Vec<&str> = lines_of(body).collect();
    let in_code = code_line_mask(&lines);
    let text = lines.iter().zip(in_code).filter(|(_, in_code)| !in_code);
    text.flat_map(|(line, _)| inline_tags(line)).collect()
}

/// `uniqueTags`: each tag once, whatever its case.
pub(super) fn unique_tags(tags: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    tags.into_iter()
        .map(|tag| trim(tag.trim_start_matches('#')).to_owned())
        .filter(|tag| !tag.is_empty() && seen.insert(tag.to_lowercase()))
        .collect()
}

/// `noteName`: the file's name without `.md`.
pub(super) fn note_name(vault_path: &str) -> &str {
    let name = vault_path.rsplit('/').next().unwrap_or(vault_path);
    match name
        .len()
        .checked_sub(3)
        .and_then(|end| name.split_at_checked(end))
    {
        Some((name, extension)) if extension.eq_ignore_ascii_case(".md") => name,
        _ => name,
    }
}
