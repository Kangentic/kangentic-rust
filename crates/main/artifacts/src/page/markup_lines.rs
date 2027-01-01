//! Breaks a page's markup into lines an agent's tools can read, without changing what the page shows.

use std::sync::LazyLock;

use regex::Regex;

/// What is inside one of these is text and not markup.
const RAW_TEXT_ELEMENTS: [&str; 10] = [
    "script",
    "style",
    "textarea",
    "title",
    "xmp",
    "iframe",
    "noembed",
    "noframes",
    "noscript",
    "plaintext",
];

/// `/<\/(name)[\s/>]/i` for each of them, in the same order.
#[expect(clippy::expect_used, reason = "the patterns are constants")]
static CLOSING_TAGS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    RAW_TEXT_ELEMENTS
        .iter()
        .map(|name| {
            // JavaScript's `\s`, and its `i` without Unicode case folding: `ſ` is no `s` there.
            let name: String = name
                .chars()
                .map(|letter| format!("[{letter}{}]", letter.to_ascii_uppercase()))
                .collect();
            Regex::new(&format!(r"</{name}[\s\u{{feff}}/>--\u{{85}}]")).expect("a constant pattern")
        })
        .collect()
});

/// The name of a tag, as in `/^<\/?([a-zA-Z][a-zA-Z0-9:-]*)/`.
fn tag_name(tag: &str) -> Option<String> {
    let name = tag.strip_prefix('<')?;
    let name = name.strip_prefix('/').unwrap_or(name);
    if !name.starts_with(|first: char| first.is_ascii_alphabetic()) {
        return None;
    }
    let end = name
        .find(|character: char| {
            !(character.is_ascii_alphanumeric() || matches!(character, ':' | '-'))
        })
        .unwrap_or(name.len());
    Some(name[..end].to_ascii_lowercase())
}

/// The markup with a line break inside each tag, before its `>`. No text gains a space that way.
#[must_use]
pub fn markup_lines(html: &str) -> String {
    let mut lines = String::with_capacity(html.len() + html.len() / 16);
    let mut index = 0;
    while index < html.len() {
        let Some(open) = html[index..].find('<').map(|found| index + found) else {
            lines.push_str(&html[index..]);
            break;
        };
        lines.push_str(&html[index..open]);
        if html[open..].starts_with("<!--") {
            let end = html[open + 4..].find("-->");
            let stop = end.map_or(html.len(), |end| open + 4 + end + 3);
            lines.push_str(&html[open..stop]);
            index = stop;
            continue;
        }
        let next = html.as_bytes().get(open + 1).copied().unwrap_or_default();
        if !(next.is_ascii_alphabetic() || matches!(next, b'/' | b'!' | b'?')) {
            lines.push('<');
            index = open + 1;
            continue;
        }
        let mut quoted = false;
        let closed = html[open + 1..].bytes().position(|byte| {
            if byte == b'"' {
                quoted = !quoted;
            }
            byte == b'>' && !quoted
        });
        let Some(end) = closed.map(|closed| open + 1 + closed) else {
            lines.push_str(&html[open..]);
            break;
        };
        let tag = &html[open..end];
        index = end + 1;
        if matches!(next, b'!' | b'?') {
            lines.push_str(tag);
            lines.push('>');
            continue;
        }
        let bare = tag.strip_suffix('/');
        lines.push_str(bare.unwrap_or(tag));
        lines.push_str(if bare.is_some() { "\n/>" } else { "\n>" });
        if next == b'/' || bare.is_some() {
            continue;
        }
        let raw =
            tag_name(tag).and_then(|name| RAW_TEXT_ELEMENTS.iter().position(|raw| *raw == name));
        let Some(raw) = raw else { continue };
        let stop = CLOSING_TAGS[raw]
            .find_at(html, index)
            .map_or(html.len(), |found| found.start());
        lines.push_str(&html[index..stop]);
        index = stop;
    }
    lines
}
