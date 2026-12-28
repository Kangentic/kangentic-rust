//! Reads the properties at the top of a note: `frontmatter.ts`.
//!
//! This is the part of YAML that Obsidian writes. The original does not use a YAML library either.

use std::sync::LazyLock;

use kangentic_shared_domain::js::{join_spaces, trim_end, trim_start};
use regex::{Captures, Regex};
use serde::Serialize;

use super::js_pattern;
use super::markdown_text::lines_of;
use crate::js::trim;

/// The value of a property.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub(super) enum PropertyValue {
    Text(String),
    List(Vec<String>),
}

/// `NoteProperty`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(super) struct NoteProperty {
    pub(super) key: String,
    pub(super) value: PropertyValue,
}

/// `splitNote`: the properties of a note, and its text after them.
pub(super) fn split_note(text: &str) -> (Vec<NoteProperty>, &str) {
    static FRONTMATTER: LazyLock<Regex> = LazyLock::new(|| {
        js_pattern(r"^\u{FEFF}?---[ \t]*\r?\n(?:((?s:.)*?)\r?\n)??---[ \t]*(?:\r?\n|$)")
    });
    match FRONTMATTER.captures(text) {
        Some(found) => {
            let block = found.get(1).map_or("", |block| block.as_str());
            (parse_properties(block), &text[found[0].len()..])
        }
        None => (Vec::new(), text.strip_prefix('\u{FEFF}').unwrap_or(text)),
    }
}

/// `propertyValue`
fn property_value<'note>(
    properties: &'note [NoteProperty],
    key: &str,
) -> Option<&'note PropertyValue> {
    properties
        .iter()
        .find(|property| property.key.to_lowercase() == key)
        .map(|property| &property.value)
}

/// `propertyText`: the text of a property, or the first of its list. The key is in small letters.
pub(super) fn property_text<'note>(
    properties: &'note [NoteProperty],
    key: &str,
) -> Option<&'note str> {
    let text = match property_value(properties, key)? {
        PropertyValue::Text(text) => text,
        PropertyValue::List(entries) => entries.first()?,
    };
    Some(trim(text)).filter(|text| !text.is_empty())
}

/// `isKanbanBoard`: whether the Kanban plugin shows this note as a board.
pub(super) fn is_kanban_board(properties: &[NoteProperty]) -> bool {
    property_value(properties, "kanban-plugin").is_some()
}

/// `propertyList`
pub(super) fn property_list<'note>(
    properties: &'note [NoteProperty],
    key: &str,
) -> Vec<&'note str> {
    let entries: Vec<&str> = match property_value(properties, key) {
        None => Vec::new(),
        Some(PropertyValue::Text(text)) => text.split(',').collect(),
        Some(PropertyValue::List(entries)) => entries.iter().map(String::as_str).collect(),
    };
    entries
        .into_iter()
        .map(trim)
        .filter(|entry| !entry.is_empty())
        .collect()
}

fn is_blank(line: &str) -> bool {
    trim(line).is_empty()
}

fn parse_properties(block: &str) -> Vec<NoteProperty> {
    static TOP_LEVEL_KEY: LazyLock<Regex> =
        LazyLock::new(|| js_pattern(r#"^([^\s#'"\-][^:]*?|"[^"]*"|'[^']*'):(?:[ \t]+(ANY*))?$"#));
    let mut properties = Vec::new();
    let mut lines = lines_of(block).peekable();
    while let Some(line) = lines.next() {
        if is_blank(line) || trim_start(line).starts_with('#') {
            continue;
        }
        let Some(found) = TOP_LEVEL_KEY.captures(line) else {
            continue;
        };
        let rest = found.get(2).map_or("", |rest| rest.as_str());
        let mut children = Vec::new();
        while let Some(child) = lines.next_if(|line| {
            is_blank(line) || line.starts_with([' ', '\t']) || line.starts_with("- ")
        }) {
            children.push(child);
        }
        while children.pop_if(|line| is_blank(line)).is_some() {}
        properties.push(NoteProperty {
            key: unquote(trim(&found[1])),
            value: parse_value(strip_comment(trim(rest)), &children),
        });
    }
    properties
}

fn parse_value(rest: &str, children: &[&str]) -> PropertyValue {
    static ITEM: LazyLock<Regex> = LazyLock::new(|| js_pattern(r"^\s*-(?:\s|$)"));
    match rest {
        "|" | "|+" | "|-" => return PropertyValue::Text(dedent(children).join("\n")),
        ">" | ">+" | ">-" => {
            let text = join_spaces(&dedent(children).join(" "));
            return PropertyValue::Text(trim(&text).to_owned());
        }
        "" => {}
        _ => {
            let inner = rest
                .strip_prefix('[')
                .and_then(|rest| rest.strip_suffix(']'));
            return match inner.filter(|inner| !inner.starts_with('[')) {
                Some(inner) => PropertyValue::List(split_flow_list(inner)),
                None => PropertyValue::Text(unquote(rest)),
            };
        }
    }
    let items: Vec<&str> = children
        .iter()
        .copied()
        .filter(|line| !is_blank(line))
        .collect();
    if items.is_empty() {
        return PropertyValue::Text(String::new());
    }
    let entries: Option<Vec<String>> = items
        .iter()
        .map(|line| {
            let mark = ITEM.find(line)?;
            Some(unquote(strip_comment(trim(&line[mark.end()..]))))
        })
        .collect();
    entries.map_or_else(
        || PropertyValue::Text(dedent(children).join("\n")),
        |entries| PropertyValue::List(filled(entries)),
    )
}

fn filled(mut entries: Vec<String>) -> Vec<String> {
    entries.retain(|entry| !entry.is_empty());
    entries
}

/// `splitFlowList`: the entries of `[a, "b, c"]`.
fn split_flow_list(inner: &str) -> Vec<String> {
    let mut quote = None;
    let entries = inner.split(|character: char| {
        match quote {
            Some(open) if character == open => quote = None,
            None if matches!(character, '"' | '\'') => quote = Some(character),
            _ => {}
        }
        quote.is_none() && character == ','
    });
    filled(entries.map(|entry| unquote(trim(entry))).collect())
}

fn unquote(text: &str) -> String {
    static ESCAPED: LazyLock<Regex> = LazyLock::new(|| js_pattern(r#"\\(["\\nt])"#));
    let between = |quote: char| text.strip_prefix(quote)?.strip_suffix(quote);
    if let Some(text) = between('"') {
        let unescaped = ESCAPED.replace_all(text, |escaped: &Captures<'_>| match &escaped[1] {
            "n" => "\n".to_owned(),
            "t" => "\t".to_owned(),
            itself => itself.to_owned(),
        });
        return unescaped.into_owned();
    }
    between('\'').map_or_else(|| text.to_owned(), |text| text.replace("''", "'"))
}

fn strip_comment(text: &str) -> &str {
    static COMMENT: LazyLock<Regex> = LazyLock::new(|| js_pattern(r"\s#"));
    if text.starts_with(['"', '\'']) {
        return text;
    }
    COMMENT
        .find(text)
        .map_or(text, |comment| trim_end(&text[..comment.start()]))
}

/// The lines without the indent they share.
fn dedent(lines: &[&str]) -> Vec<String> {
    let indent = |line: &&str| line.len() - line.trim_start_matches([' ', '\t']).len();
    let shared = lines
        .iter()
        .filter(|line| !is_blank(line))
        .map(indent)
        .min()
        .unwrap_or_default();
    lines
        .iter()
        .map(|line| line.chars().skip(shared).collect())
        .collect()
}
