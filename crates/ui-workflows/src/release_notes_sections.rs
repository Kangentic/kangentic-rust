//! The notes of a release, in its sections: breaking changes, features, fixes and the rest.

use kangentic_shared_domain::js;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ReleaseSectionKey {
    Breaking,
    Features,
    Fixes,
    Other,
    Unknown,
}

const KNOWN_ORDER: [ReleaseSectionKey; 4] = [
    ReleaseSectionKey::Breaking,
    ReleaseSectionKey::Features,
    ReleaseSectionKey::Fixes,
    ReleaseSectionKey::Other,
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReleaseSection {
    pub key: ReleaseSectionKey,
    pub title: String,
    pub items: Vec<String>,
}

/// `None` for a heading that is the name of a member every JavaScript object has. The original finds that member in
/// its table, so such a section is never shown.
#[must_use]
pub fn section_key_for_heading(heading: &str) -> Option<ReleaseSectionKey> {
    let normalized = js::trim(heading)
        .to_lowercase()
        .replace(['\u{2018}', '\u{2019}'], "'");
    let normalized = normalized.strip_suffix(':').unwrap_or(&normalized);
    Some(match normalized {
        "breaking changes" | "breaking change" | "breaking" => ReleaseSectionKey::Breaking,
        "features" | "feature" | "what's new" | "whats new" | "new" => ReleaseSectionKey::Features,
        "fixes" | "fix" | "bug fixes" => ReleaseSectionKey::Fixes,
        "other" => ReleaseSectionKey::Other,
        "constructor" | "__proto__" => return None,
        _ => ReleaseSectionKey::Unknown,
    })
}

const COMMENT_OPEN: &str = "<!--";
const COMMENT_CLOSE: &str = "-->";

fn is_line_end(character: char) -> bool {
    matches!(character, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

fn without_closed_comments(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(COMMENT_OPEN) {
        let (before, comment) = rest.split_at(start);
        let inside = comment.get(COMMENT_OPEN.len()..).unwrap_or_default();
        let Some((_, after)) = inside.split_once(COMMENT_CLOSE) else {
            break;
        };
        kept.push_str(before);
        rest = after;
    }
    kept.push_str(rest);
    kept
}

/// Changes a text until nothing changes any more: removing an inner comment can make another one.
fn until_same(mut text: String, change: impl Fn(&str) -> String) -> String {
    loop {
        let next = change(&text);
        if next == text {
            return text;
        }
        text = next;
    }
}

/// Where a comment opens at the start of a line, up to three spaces in.
fn unclosed_block_start(text: &str) -> Option<usize> {
    let after_ends = text
        .char_indices()
        .filter(|(_, character)| is_line_end(*character));
    let line_starts = after_ends.map(|(at, character)| at + character.len_utf8());
    std::iter::once(0).chain(line_starts).find(|start| {
        let line = text.get(*start..).unwrap_or_default();
        let opened = line.trim_start_matches(' ');
        line.len() - opened.len() <= 3 && opened.starts_with(COMMENT_OPEN)
    })
}

fn strip_html_comments(markdown: &str) -> String {
    let mut text = until_same(markdown.to_owned(), without_closed_comments);
    if let Some(start) = unclosed_block_start(&text) {
        text.truncate(start);
    }
    until_same(text, |text| text.replace(COMMENT_OPEN, ""))
}

/// The title of a line that is a heading. The line has no space at its end.
fn heading_title(line: &str) -> Option<&str> {
    let after_marks = line.trim_start_matches('#');
    let level = line.len() - after_marks.len();
    let title = js::trim_start(after_marks);
    if !(1..=6).contains(&level) || title.len() == after_marks.len() {
        return None;
    }
    // A run of `#` at the end closes the heading, when a space stands before it.
    let open = title.trim_end_matches('#');
    let closed = js::trim_end(open);
    let title = if open.len() < title.len() && closed.len() < open.len() {
        closed
    } else {
        title
    };
    (!title.contains(is_line_end)).then_some(title)
}

/// What a line of a list says. The line has no space at its end.
fn item_text(line: &str) -> Option<&str> {
    let marked = js::trim_start(line);
    let indent = line.get(..line.len() - marked.len()).unwrap_or_default();
    let after_mark = marked.strip_prefix(['-', '*', '+'])?;
    let text = js::trim_start(after_mark);
    let is_item = js::length(indent) <= 3 && text.len() < after_mark.len();
    (is_item && !text.contains(is_line_end)).then_some(text)
}

/// The section a line falls in while the notes are read.
struct OpenSection {
    /// `None` as in [`section_key_for_heading`].
    key: Option<ReleaseSectionKey>,
    title: String,
    items: Vec<String>,
}

fn read_sections(notes: &str) -> Vec<OpenSection> {
    let mut sections: Vec<OpenSection> = Vec::new();
    let mut follows_item = false;
    for line in notes.split('\n') {
        let line = js::trim_end(line);
        if line.is_empty() {
            follows_item = false;
            continue;
        }
        if let Some(title) = heading_title(line) {
            sections.push(OpenSection {
                key: section_key_for_heading(title),
                title: title.to_owned(),
                items: Vec::new(),
            });
            follows_item = false;
            continue;
        }
        if sections.is_empty() {
            sections.push(OpenSection {
                key: Some(ReleaseSectionKey::Unknown),
                title: String::new(),
                items: Vec::new(),
            });
        }
        let Some(section) = sections.last_mut() else {
            continue;
        };
        let is_indented = js::trim_start(line).len() < line.len();
        match (item_text(line), section.items.last_mut()) {
            (Some(text), _) => section.items.push(text.to_owned()),
            (None, Some(last)) if follows_item && is_indented => {
                last.push(' ');
                last.push_str(js::trim(line));
            }
            (None, _) => section.items.push(js::trim(line).to_owned()),
        }
        follows_item = true;
    }
    sections
}

/// The sections that say something, the known ones first and in their order.
#[must_use]
pub fn parse_release_sections(markdown: &str) -> Vec<ReleaseSection> {
    let mut known: Vec<ReleaseSection> = Vec::new();
    let mut unknown = Vec::new();
    for OpenSection { key, title, items } in read_sections(&strip_html_comments(markdown)) {
        let Some(key) = key.filter(|_| !items.is_empty()) else {
            continue;
        };
        let section = ReleaseSection { key, title, items };
        if key == ReleaseSectionKey::Unknown {
            unknown.push(section);
        } else if let Some(existing) = known.iter_mut().find(|existing| existing.key == key) {
            existing.items.extend(section.items);
        } else {
            known.push(section);
        }
    }
    known.sort_by_key(|section| KNOWN_ORDER.iter().position(|key| *key == section.key));
    known.extend(unknown);
    known
}

/// How many items each section has, in the order the sections come.
#[must_use]
pub fn release_section_counts(sections: &[ReleaseSection]) -> Vec<(ReleaseSectionKey, usize)> {
    let mut counts: Vec<(ReleaseSectionKey, usize)> = Vec::new();
    for section in sections {
        match counts.iter_mut().find(|(key, _)| *key == section.key) {
            Some((_, count)) => *count += section.items.len(),
            None => counts.push((section.key, section.items.len())),
        }
    }
    counts
}
