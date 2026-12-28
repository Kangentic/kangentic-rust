//! A command's arguments.
//!
//! An agent's arguments have passed the tool list's checks. A phone's have not: it can send any JSON. Where the
//! original then fails with JavaScript's own `TypeError`, a value of the wrong type reads as a missing one here.

use std::borrow::Cow;

use serde_json::{Map, Value};

use crate::js::{is_truthy, to_text};

#[derive(Debug, Clone, Copy)]
pub(crate) struct Params<'a>(pub(crate) &'a Map<String, Value>);

impl<'a> Params<'a> {
    /// The argument as it came. `None` when it is missing, which is not the same as `null`.
    pub(crate) fn given(self, name: &str) -> Option<&'a Value> {
        self.0.get(name)
    }

    /// The argument, unless it is missing or `null`.
    pub(crate) fn value(self, name: &str) -> Option<&'a Value> {
        self.given(name).filter(|value| !value.is_null())
    }

    pub(crate) fn text(self, name: &str) -> Option<&'a str> {
        self.given(name)?.as_str()
    }

    /// The text, unless it is empty. JavaScript takes an empty one for none.
    pub(crate) fn filled(self, name: &str) -> Option<&'a str> {
        self.text(name).filter(|text| !text.is_empty())
    }

    /// An id. A number is one too, which nothing has.
    pub(crate) fn id(self, name: &str) -> Option<Cow<'a, str>> {
        match self.given(name)? {
            Value::String(id) if !id.is_empty() => Some(id.into()),
            number @ Value::Number(_) if is_truthy(number) => Some(to_text(Some(number)).into()),
            _ => None,
        }
    }
}
