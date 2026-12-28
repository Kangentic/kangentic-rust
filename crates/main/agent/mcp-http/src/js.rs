//! Text and arguments the way JavaScript handles them, where `kangentic_shared_domain::js` has no helper.

use kangentic_shared_domain::js::{first_units, length, stringify};
use regex::Regex;
use serde_json::{Map, Value};

#[expect(
    clippy::expect_used,
    reason = "the patterns are constants, and the tests use each"
)]
pub(crate) fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("a valid pattern")
}

/// `text.slice(0, units)`. Half an emoji becomes U+FFFD, because Rust text cannot hold one.
pub(crate) fn cut(text: &str, units: usize) -> String {
    let kept = first_units(text, units);
    let mut cut = kept.to_owned();
    if kept.len() < text.len() && length(kept) < units {
        cut.push(char::REPLACEMENT_CHARACTER);
    }
    cut
}

/// `text.slice(units)`, where half an emoji becomes U+FFFD too.
pub(crate) fn after(text: &str, units: usize) -> String {
    let passed = first_units(text, units);
    let rest = &text[passed.len()..];
    if length(passed) == units || rest.is_empty() {
        return rest.to_owned();
    }
    let mut characters = rest.chars();
    characters.next();
    format!("{}{}", char::REPLACEMENT_CHARACTER, characters.as_str())
}

/// A text that JavaScript counts as given, which an empty one is not.
pub(crate) fn filled<Text: AsRef<str>>(text: Option<Text>) -> Option<Text> {
    text.filter(|text| !text.as_ref().is_empty())
}

/// The longest text or list an argument may be, for its schema.
pub(crate) const fn limit(length: usize) -> u64 {
    length as u64
}

/// The arguments among `names` that are there, in this order.
pub(crate) fn pick(arguments: &Map<String, Value>, names: &[&str]) -> Map<String, Value> {
    let given = |name: &&str| Some(((*name).to_owned(), arguments.get(*name)?.clone()));
    names.iter().filter_map(given).collect()
}

/// The arguments of a call, read by name.
pub(crate) trait Arguments {
    /// The text under `name`, when there is one.
    fn text(&self, name: &str) -> Option<&str>;

    /// Whether `name` is `true`.
    fn flag(&self, name: &str) -> bool;

    /// The whole number under `name`, when there is one that is not negative.
    fn whole(&self, name: &str) -> Option<usize>;
}

impl Arguments for Map<String, Value> {
    fn text(&self, name: &str) -> Option<&str> {
        self.get(name).and_then(Value::as_str)
    }

    fn flag(&self, name: &str) -> bool {
        self.get(name) == Some(&Value::Bool(true))
    }

    fn whole(&self, name: &str) -> Option<usize> {
        let number = self.get(name)?.as_f64()?;
        (number >= 0.0).then_some(number as usize)
    }
}

/// `String(value)`
pub(crate) fn text_of(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(items) => join(items, ","),
        Value::Object(_) => "[object Object]".to_owned(),
        plain => stringify(plain),
    }
}

/// `items.join(separator)`, where `null` is an empty text.
pub(crate) fn join(items: &[Value], separator: &str) -> String {
    let texts: Vec<_> = items
        .iter()
        .map(|item| {
            if item.is_null() {
                String::new()
            } else {
                text_of(item)
            }
        })
        .collect();
    texts.join(separator)
}
