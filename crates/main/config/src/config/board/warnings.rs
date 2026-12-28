//! What is said about a board's file, a line for each thing.

use kangentic_i18n::{Text, Value as Shown};
use kangentic_shared_types::Number;
use serde_json::Value;

use super::json::string_of;

/// The language the lines are in: [`Text::show`] for the owner, and [`Text::english`] for an agent or the log.
pub type Translate = fn(&Text) -> String;

/// The lines so far (`BoardWarnings`).
pub(super) struct Warnings {
    pub lines: Vec<String>,
    pub translate: Translate,
}

impl Warnings {
    pub fn new(translate: Translate) -> Self {
        Self {
            lines: Vec::new(),
            translate,
        }
    }

    pub fn push(&mut self, warning: &Text) {
        self.lines.push((self.translate)(warning));
    }
}

/// A value of the file inside a text.
pub(super) fn shown(value: Option<&Value>) -> Shown {
    match value {
        None | Some(Value::Null) => Shown::Missing,
        Some(Value::Number(number)) => Number::new(number.as_f64().unwrap_or(f64::NAN))
            .get()
            .into(),
        Some(value) => string_of(value).into(),
    }
}

/// Names in quotes: `"a", "b"`.
pub(super) fn quoted<'name>(names: impl Iterator<Item = &'name String>) -> String {
    names
        .map(|name| format!("\"{name}\""))
        .collect::<Vec<_>>()
        .join(", ")
}
