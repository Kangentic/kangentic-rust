//! `pasted-content.ts`: Claude writes a pasted text into its conversation between tags of its own.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;

const OPENING_PREFIX: &str = "<pasted_content";

static OPENING_TAG: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r#"<pasted_content(?: id="([^"<>\n]{0,64})")?>"#, ""));
static CLOSING_TAG: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r#"<\/pasted_content(?: id="([^"<>\n]{0,64})")?>"#, ""));

/// The first tag from a place on.
fn first_closing_from(tags: Option<&Vec<Range<usize>>>, from: usize) -> Option<&Range<usize>> {
    let tags = tags?;
    tags.get(tags.partition_point(|tag| tag.start < from))
}

/// The text without one line end at its start and one at its end.
fn without_outer_line_ends(text: &str) -> &str {
    let text = text
        .strip_prefix("\r\n")
        .or_else(|| text.strip_prefix('\n'))
        .unwrap_or(text);
    text.strip_suffix("\r\n")
        .or_else(|| text.strip_suffix('\n'))
        .unwrap_or(text)
}

/// The text without the tags around each paste. A paste with no closing tag stays as it is.
#[must_use]
pub fn unwrap_pasted_content(text: &str) -> String {
    if !text.contains(OPENING_PREFIX) {
        return text.to_owned();
    }
    let mut closing_by_id: HashMap<&str, Vec<Range<usize>>> = HashMap::new();
    for found in CLOSING_TAG.captures_iter(text) {
        let id = found.get(1).map_or("", |id| id.as_str());
        if let Some(tag) = found.get(0) {
            closing_by_id.entry(id).or_default().push(tag.range());
        }
    }
    if closing_by_id.is_empty() {
        return text.to_owned();
    }
    let mut unwrapped = String::new();
    let mut copied_up_to = 0;
    for found in OPENING_TAG.captures_iter(text) {
        let Some(tag) = found.get(0).filter(|tag| tag.start() >= copied_up_to) else {
            continue;
        };
        let id = found.get(1).map(|id| id.as_str());
        let same_id = first_closing_from(closing_by_id.get(id.unwrap_or("")), tag.end());
        let no_id = id.and_then(|_| first_closing_from(closing_by_id.get(""), tag.end()));
        let closing = match (same_id, no_id) {
            (Some(same_id), Some(no_id)) if no_id.start <= same_id.start => no_id,
            (Some(same_id), _) => same_id,
            (None, Some(no_id)) => no_id,
            (None, None) => continue,
        };
        unwrapped.push_str(&text[copied_up_to..tag.start()]);
        unwrapped.push_str(without_outer_line_ends(&text[tag.end()..closing.start]));
        copied_up_to = closing.end;
    }
    unwrapped.push_str(&text[copied_up_to..]);
    unwrapped
}
