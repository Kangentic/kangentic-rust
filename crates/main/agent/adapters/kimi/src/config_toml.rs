//! What the app reads of Kimi's `config.toml`.
//!
//! The original reads the few lines it needs by hand and passes over the rest, so a file that is no valid TOML
//! still gives its models. A TOML library would refuse it.

use indexmap::IndexMap;
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};

use crate::text::lines;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KimiModelEntry {
    pub alias: String,
    pub display_name: Option<String>,
    pub max_context_size: Option<Number>,
    pub support_efforts: Vec<String>,
    pub default_effort: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KimiCodeConfig {
    pub default_model: Option<String>,
    pub models: Vec<KimiModelEntry>,
}

#[derive(Debug, Clone)]
enum Scalar {
    Text(String),
    Number(f64),
    Bool,
    List(Vec<String>),
}

type Fields = IndexMap<String, Scalar>;

/// `parseKimiCodeConfig(text)`
#[must_use]
pub fn parse_kimi_code_config(text: &str) -> KimiCodeConfig {
    let mut default_model = None;
    let mut fields_by_alias: IndexMap<String, Fields> = IndexMap::new();
    let mut overrides_by_alias: IndexMap<String, Fields> = IndexMap::new();
    // `None` inside a table of a list, whose lines say nothing here.
    let mut table_path = Some(Vec::new());
    let mut lines = lines(text.strip_prefix('\u{FEFF}').unwrap_or(text)).peekable();
    while let Some(line) = lines.next() {
        let line = js::trim(without_comment(line));
        if line.is_empty() {
            continue;
        }
        if line.starts_with("[[") {
            table_path = None;
            continue;
        }
        if line.starts_with('[') {
            let close = line.rfind(']');
            table_path = close.and_then(|close| parse_dotted_key(&line[1..close]));
            if let Some([models, alias, ..]) = table_path.as_deref()
                && models == "models"
            {
                fields_by_alias.entry(alias.clone()).or_default();
            }
            continue;
        }
        let Some(table_path) = &table_path else {
            continue;
        };
        let Some(equals) = find_unquoted(line, b'=').filter(|equals| *equals > 0) else {
            continue;
        };
        let Some(key_path) = parse_dotted_key(&line[..equals]) else {
            continue;
        };
        let mut raw = js::trim(&line[equals + 1..]).to_owned();
        let delimiter = ["\"\"\"", "'''"]
            .into_iter()
            .find(|quotes| raw.starts_with(quotes));
        if let Some(delimiter) = delimiter {
            // A text of many lines is passed over, with the line it ends in.
            if !raw[3..].contains(delimiter) {
                // This only skips to the line where the text ends.
                let _ = lines.by_ref().find(|line| line.contains(delimiter));
            }
            continue;
        }
        if raw.starts_with('[') {
            while find_unquoted(&raw, b']').is_none()
                && let Some(next) = lines.next()
            {
                raw.push(' ');
                raw.push_str(js::trim(without_comment(next)));
            }
        }
        let Some(value) = parse_value(&raw) else {
            continue;
        };
        let full_path = [table_path.as_slice(), key_path.as_slice()].concat();
        match full_path.as_slice() {
            [key] => {
                if let ("default_model", Scalar::Text(model)) = (key.as_str(), value)
                    && !model.is_empty()
                {
                    default_model = Some(model);
                }
            }
            [models, alias, key] if models == "models" => {
                let fields = fields_by_alias.entry(alias.clone()).or_default();
                fields.insert(key.clone(), value);
            }
            [models, alias, overrides, key] if models == "models" && overrides == "overrides" => {
                fields_by_alias.entry(alias.clone()).or_default();
                let fields = overrides_by_alias.entry(alias.clone()).or_default();
                fields.insert(key.clone(), value);
            }
            _ => {}
        }
    }
    let models = fields_by_alias.into_iter().map(|(alias, fields)| {
        let overrides = overrides_by_alias.get(&alias);
        model_entry(alias, &fields, overrides)
    });
    KimiCodeConfig {
        models: models.collect(),
        default_model,
    }
}

fn model_entry(alias: String, fields: &Fields, overrides: Option<&Fields>) -> KimiModelEntry {
    let field = |name: &str| {
        overrides
            .and_then(|overrides| overrides.get(name))
            .or_else(|| fields.get(name))
    };
    let text = |name: &str| match field(name) {
        Some(Scalar::Text(text)) => Some(text.as_str()),
        _ => None,
    };
    let is_filled = |text: &&str| !text.is_empty();
    KimiModelEntry {
        display_name: text("display_name")
            .map(js::trim)
            .filter(is_filled)
            .map(str::to_owned),
        max_context_size: match field("max_context_size") {
            Some(Scalar::Number(size)) if *size > 0.0 => Some(Number::new(*size)),
            _ => None,
        },
        support_efforts: match field("support_efforts") {
            Some(Scalar::List(efforts)) => {
                let filled = efforts.iter().filter(|effort| !effort.is_empty());
                filled.cloned().collect()
            }
            _ => Vec::new(),
        },
        default_effort: text("default_effort").filter(is_filled).map(str::to_owned),
        alias,
    }
}

fn without_comment(line: &str) -> &str {
    find_unquoted(line, b'#').map_or(line, |hash| &line[..hash])
}

/// Where `target` first stands outside quotes. What is looked for is ASCII, so bytes will do.
fn find_unquoted(text: &str, target: u8) -> Option<usize> {
    let mut quote = None;
    let mut bytes = text.bytes().enumerate();
    while let Some((index, byte)) = bytes.next() {
        match quote {
            Some(b'"') if byte == b'\\' => {
                bytes.next();
            }
            Some(open) if byte == open => quote = None,
            Some(_) => {}
            None if matches!(byte, b'"' | b'\'') => quote = Some(byte),
            None if byte == target => return Some(index),
            None => {}
        }
    }
    None
}

/// The parts of `a."b.c".d`, or `None` when it is no key.
fn parse_dotted_key(text: &str) -> Option<Vec<String>> {
    let skip_blanks = |rest: &mut &str| *rest = rest.trim_start_matches([' ', '\t']);
    let mut parts = Vec::new();
    let mut rest = js::trim(text);
    while !rest.is_empty() {
        skip_blanks(&mut rest);
        if let Some((part, after)) = take_quoted(rest) {
            parts.push(part?);
            rest = after;
        } else {
            let is_bare = |character: char| {
                character.is_ascii_alphanumeric() || matches!(character, '_' | '-')
            };
            let end = rest
                .find(|character| !is_bare(character))
                .unwrap_or(rest.len());
            if end == 0 {
                return None;
            }
            parts.push(rest[..end].to_owned());
            rest = &rest[end..];
        }
        skip_blanks(&mut rest);
        if !rest.is_empty() {
            rest = rest.strip_prefix('.')?;
        }
    }
    (!parts.is_empty()).then_some(parts)
}

/// The quoted text at the start, and what follows it. `None` when no quote starts the text, and a text of `None`
/// when the quote never closes.
fn take_quoted(text: &str) -> Option<(Option<String>, &str)> {
    let quote = *text.as_bytes().first()?;
    if !matches!(quote, b'"' | b'\'') {
        return None;
    }
    let mut bytes = text.bytes().enumerate().skip(1);
    while let Some((index, byte)) = bytes.next() {
        if quote == b'"' && byte == b'\\' {
            bytes.next();
        } else if byte == quote {
            let inner = &text[1..index];
            let inner = if quote == b'"' {
                unescape_basic(inner)
            } else {
                inner.to_owned()
            };
            return Some((Some(inner), &text[index + 1..]));
        }
    }
    Some((None, ""))
}

fn unescape_basic(text: &str) -> String {
    let mut unescaped = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        let escaped = characters.peek().filter(|_| character == '\\');
        let replacement = escaped.and_then(|escaped| match escaped {
            'b' => Some('\u{8}'),
            'f' => Some('\u{C}'),
            'n' => Some('\n'),
            'r' => Some('\r'),
            't' => Some('\t'),
            '"' | '\\' | '/' => Some(*escaped),
            _ => None,
        });
        if replacement.is_some() {
            characters.next();
        }
        unescaped.push(replacement.unwrap_or(character));
    }
    unescaped
}

fn parse_value(raw: &str) -> Option<Scalar> {
    let value = js::trim(raw);
    if let Some((text, _)) = take_quoted(value) {
        return text.map(Scalar::Text);
    }
    if value == "true" || value == "false" {
        return Some(Scalar::Bool);
    }
    if let Some(number) = parse_integer(value) {
        return Some(Scalar::Number(number));
    }
    let inner = value.strip_prefix('[')?;
    let close = find_unquoted(value, b']')?;
    let mut rest = js::trim(&inner[..close - 1]);
    let mut items = Vec::new();
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix(',') {
            rest = js::trim(after);
            continue;
        }
        let (item, after) = take_quoted(rest)?;
        items.push(item?);
        rest = js::trim(after);
    }
    Some(Scalar::List(items))
}

/// A whole number, with the `_` TOML allows between its digits: `/^[+-]?\d[\d_]*$/`.
fn parse_integer(value: &str) -> Option<f64> {
    let digits = value.strip_prefix(['+', '-']).unwrap_or(value);
    let is_number = digits.starts_with(|first: char| first.is_ascii_digit())
        && digits
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'_');
    is_number.then(|| value.replace('_', "").parse().ok())?
}
