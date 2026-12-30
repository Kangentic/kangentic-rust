//! Values of a page, compared as Playwright compares them.
use serde_json::Value;

use crate::steps::attempt;

/// Whether `seen` is `wanted`. A number is a number, with a point or without. An object may have more than `wanted` asks for, at any
/// depth, and a list may not. This is `toMatchObject`.
#[must_use]
pub fn matches(seen: &Value, wanted: &Value) -> bool {
    match (seen, wanted) {
        (Value::Object(seen), Value::Object(wanted)) => wanted
            .iter()
            .all(|(key, wanted)| seen.get(key).is_some_and(|seen| matches(seen, wanted))),
        (Value::Array(seen), Value::Array(wanted)) => {
            seen.len() == wanted.len()
                && seen
                    .iter()
                    .zip(wanted)
                    .all(|(seen, wanted)| matches(seen, wanted))
        }
        (Value::Number(seen), Value::Number(wanted)) => seen.as_f64() == wanted.as_f64(),
        _ => seen == wanted,
    }
}

#[track_caller]
pub fn assert_matches(seen: &Value, wanted: &Value) {
    assert!(
        matches(seen, wanted),
        "it is {seen}, which has not all of {wanted}"
    );
}

/// Assertions that go on after one that did not hold, so that a failure tells all of them. This is `expect.soft`.
#[must_use = "nothing fails before `end`"]
#[derive(Default)]
pub struct Soft(Vec<String>);

impl Soft {
    pub fn check(&mut self, part: impl FnOnce()) {
        self.0.extend(attempt(part).err().map(|why| why.text()));
    }

    /// Fails when any of them did. Without this call nothing does.
    #[track_caller]
    pub fn end(self) {
        // Each of them counts already, so this is no claim of its own.
        if !self.0.is_empty() {
            panic!("{}", self.0.join("\n"));
        }
    }
}
