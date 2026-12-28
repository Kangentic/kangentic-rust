//! A Jupyter notebook as a page: its cells, and what they printed.

use std::fmt::Write;
use std::sync::LazyLock;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use kangentic_agent_common::shared::escape_html::escape_html;
use kangentic_protocol::wire::json_value::parse_json;
use kangentic_shared_domain::js::is_space;
use kangentic_shared_types::Number;
use regex::Regex;
use serde_json::{Map, Value};

use crate::originals::markdown::markdown_html;

const IMAGE_TYPES: [&str; 3] = ["image/png", "image/jpeg", "image/gif"];

#[expect(clippy::expect_used, reason = "the pattern is a constant")]
static ANSI_SEQUENCE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\x1b\[[0-9;]*[A-Za-z]").expect("a constant pattern"));

fn texts(value: &Value, between: &str) -> String {
    let lines = value.as_array().into_iter().flatten();
    let lines: Vec<&str> = lines.filter_map(Value::as_str).collect();
    lines.join(between)
}

/// A notebook holds a text whole, or as a list of its lines.
fn joined_source(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(lines) => texts(lines, ""),
        None => String::new(),
    }
}

/// `String(value ?? "")`
fn shown(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(value)) => value.to_string(),
        Some(Value::Number(number)) => Number::new(number.as_f64().unwrap_or(f64::NAN)).to_string(),
        Some(Value::Array(items)) => {
            let items: Vec<String> = items.iter().map(|item| shown(Some(item))).collect();
            items.join(",")
        }
        Some(Value::Object(_)) => "[object Object]".to_owned(),
    }
}

fn picture(kind: &str, encoded: &str) -> String {
    format!(r#"<img class="out-img" src="data:{kind};base64,{encoded}" alt="">"#)
}

/// The first of the forms an output has that the page can show.
fn rich_output(data: &Map<String, Value>) -> String {
    for kind in IMAGE_TYPES {
        let mut encoded = joined_source(data.get(kind));
        encoded.retain(|character| !is_space(character));
        let is_base64 =
            |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'=');
        if !encoded.is_empty() && encoded.bytes().all(is_base64) {
            return picture(kind, &encoded);
        }
    }
    let text = |kind: &str| Some(joined_source(data.get(kind))).filter(|text| !text.is_empty());
    if let Some(svg) = text("image/svg+xml") {
        return picture("image/svg+xml", &STANDARD.encode(svg));
    }
    if let Some(html) = text("text/html") {
        return format!(r#"<div class="out-html">{html}</div>"#);
    }
    if let Some(markdown) = text("text/markdown") {
        return format!(
            r#"<div class="out-html">{}</div>"#,
            markdown_html(&markdown)
        );
    }
    text("text/plain").map_or_else(String::new, |plain| {
        format!(r#"<pre class="out">{}</pre>"#, escape_html(&plain))
    })
}

fn output(output: &Map<String, Value>) -> String {
    match output.get("output_type").and_then(Value::as_str) {
        Some("stream") => {
            let text = joined_source(output.get("text"));
            format!(r#"<pre class="out">{}</pre>"#, escape_html(&text))
        }
        Some("error") => {
            let mut text = output
                .get("traceback")
                .map_or_else(String::new, |lines| texts(lines, "\n"));
            if text.is_empty() {
                text = format!(
                    "{}: {}",
                    shown(output.get("ename")),
                    shown(output.get("evalue"))
                );
            }
            let text = ANSI_SEQUENCE.replace_all(&text, "");
            format!(r#"<pre class="out err">{}</pre>"#, escape_html(&text))
        }
        Some("execute_result" | "display_data") => output
            .get("data")
            .and_then(Value::as_object)
            .map_or_else(String::new, rich_output),
        _ => String::new(),
    }
}

fn cell(cell: &Map<String, Value>, language: &str) -> String {
    let source = joined_source(cell.get("source"));
    match cell.get("cell_type").and_then(Value::as_str) {
        Some("markdown") => {
            format!(
                r#"<section class="cell md">{}</section>"#,
                markdown_html(&source)
            )
        }
        Some("code") => {
            let count = cell
                .get("execution_count")
                .filter(|count| count.is_number())
                .map_or_else(|| " ".to_owned(), |count| shown(Some(count)));
            let mut html = format!(
                r#"<section class="cell code"><div class="prompt">[{count}]</div><div class="body">"#
            );
            let language = if language.is_empty() {
                String::new()
            } else {
                format!(r#" data-language="{}""#, escape_html(language))
            };
            // Writing to a `String` cannot fail.
            let _ = write!(
                html,
                r#"<pre class="src"{language}>{}</pre>"#,
                escape_html(&source)
            );
            let outputs = cell.get("outputs").and_then(Value::as_array);
            html.extend(
                outputs
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_object)
                    .map(output),
            );
            html.push_str("</div></section>");
            html
        }
        _ => format!(
            r#"<section class="cell raw"><pre class="src">{}</pre></section>"#,
            escape_html(&source)
        ),
    }
}

/// The page's body, or `None` for a file that is no notebook.
#[must_use]
pub fn notebook_body(text: &str) -> Option<String> {
    let parsed = parse_json(text).ok()?;
    let notebook = parsed.as_object()?;
    let language = notebook
        .get("metadata")
        .and_then(|metadata| metadata.get("language_info")?.get("name")?.as_str())
        .unwrap_or_default();
    let cells = notebook.get("cells")?.as_array()?;
    let cells: Vec<String> = cells
        .iter()
        .filter_map(Value::as_object)
        .map(|shown| cell(shown, language))
        .collect();
    Some(format!(
        r#"<article class="doc nb">{}</article>"#,
        cells.join("\n")
    ))
}
