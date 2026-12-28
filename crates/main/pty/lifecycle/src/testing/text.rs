//! The short form the recordings write a long text in: `<x*8000>` is 8000 times `x`.

use std::sync::LazyLock;

use regex::{Captures, Regex};
use serde_json::Value;

pub fn expand(text: &str) -> String {
    static SHORT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<([^<>*]+)\*([0-9]+)>").unwrap());
    SHORT
        .replace_all(text, |found: &Captures<'_>| {
            found[1].repeat(found[2].parse().unwrap())
        })
        .into_owned()
}

fn fold(text: &str) -> String {
    static LONG: LazyLock<Regex> =
        LazyLock::new(|| Regex::new("x{100,}|é{100,}|日{100,}").unwrap());
    LONG.replace_all(text, |found: &Captures<'_>| {
        let mut run = found[0].chars();
        format!("<{}*{}>", run.next().unwrap(), run.count() + 1)
    })
    .into_owned()
}

/// Every text of a value in the short form.
pub fn fold_all(value: Value) -> Value {
    match value {
        Value::String(text) => Value::String(fold(&text)),
        Value::Array(items) => items.into_iter().map(fold_all).collect(),
        Value::Object(members) => members
            .into_iter()
            .map(|(key, member)| (key, fold_all(member)))
            .collect(),
        other => other,
    }
}
