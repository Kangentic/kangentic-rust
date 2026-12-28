//! Text files as pages: plain text, JSON, tables and Markdown.

use std::fmt::Write;

use kangentic_agent_common::shared::escape_html::escape_html;
use kangentic_protocol::wire::json_value::parse_json;
use kangentic_shared_domain::js::{length, stringify_pretty};

use crate::js::{cut, grouped};
use crate::originals::MAX_TABLE_ROWS;
use crate::originals::markdown::markdown_html;

const MAX_TABLE_COLUMNS: usize = 200;
/// A longer text is cut here, and is neither drawn as Markdown nor laid out as JSON.
pub const MAX_TEXT_CHARACTERS: usize = 2_000_000;
const BINARY_SNIFF_BYTES: usize = 8_000;

/// The bytes as text, or `None` for a file that is no UTF-8 text.
#[must_use]
pub fn decode_text(bytes: &[u8]) -> Option<&str> {
    if bytes.iter().take(BINARY_SNIFF_BYTES).any(|byte| *byte == 0) {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    // The decoder of the original drops one mark, and the original drops another.
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    Some(text.strip_prefix('\u{FEFF}').unwrap_or(text))
}

/// The records of a CSV or TSV file. `complete` is `false` when there are more than were asked for.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Delimited {
    pub rows: Vec<Vec<String>>,
    pub complete: bool,
}

/// `parseDelimited(text, separator, maxRows)`
#[must_use]
pub fn parse_delimited(text: &str, separator: char, max_rows: usize) -> Delimited {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut opened_quote = false;
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if quoted {
            if character != '"' {
                field.push(character);
            } else if characters.next_if_eq(&'"').is_some() {
                field.push('"');
            } else {
                quoted = false;
            }
            continue;
        }
        if character == '"' && field.is_empty() {
            quoted = true;
            opened_quote = true;
        } else if character == separator {
            row.push(std::mem::take(&mut field));
        } else if matches!(character, '\n' | '\r') {
            if character == '\r' {
                characters.next_if_eq(&'\n');
            }
            row.push(std::mem::take(&mut field));
            rows.push(std::mem::take(&mut row));
            opened_quote = false;
            if rows.len() >= max_rows {
                let complete = characters.peek().is_none();
                return Delimited { rows, complete };
            }
        } else {
            field.push(character);
        }
    }
    if !field.is_empty() || !row.is_empty() || opened_quote {
        row.push(field);
        rows.push(row);
    }
    Delimited {
        rows,
        complete: true,
    }
}

fn cells(row: &[String], tag: &str) -> String {
    row.iter()
        .take(MAX_TABLE_COLUMNS)
        .map(|cell| format!("<{tag}>{}</{tag}>", escape_html(cell)))
        .collect()
}

pub(super) fn table_body(text: &str, separator: char) -> String {
    let Delimited { rows, complete } = parse_delimited(text, separator, MAX_TABLE_ROWS);
    let Some((header, body)) = rows.split_first() else {
        return r#"<pre class="text"></pre>"#.to_owned();
    };
    let mut html = format!(
        "<table class=\"grid\">\n<thead><tr>{}</tr></thead>\n<tbody>\n",
        cells(header, "th")
    );
    for row in body {
        // Writing to a `String` cannot fail.
        let _ = writeln!(html, "<tr>{}</tr>", cells(row, "td"));
    }
    html.push_str("</tbody></table>");
    if !complete {
        let shown = grouped(MAX_TABLE_ROWS);
        let _ = write!(html, "\n<div class=\"more\">1 - {shown} \u{2026}</div>");
    }
    html
}

pub(super) fn text_body(text: &str, extension: &str) -> String {
    let laid_out = (extension == ".json" && length(text) <= MAX_TEXT_CHARACTERS)
        .then(|| parse_json(text).ok())
        .flatten()
        .map(|value| stringify_pretty(&value));
    let shown = laid_out.as_deref().unwrap_or(text);
    let kept = cut(shown, MAX_TEXT_CHARACTERS);
    let more = if *kept != *shown {
        "<div class=\"more\">\u{2026}</div>"
    } else {
        ""
    };
    format!("<pre class=\"text\">{}</pre>{more}", escape_html(&kept))
}

pub(super) fn markdown_body(text: &str) -> String {
    format!("<article class=\"doc\">{}</article>", markdown_html(text))
}
