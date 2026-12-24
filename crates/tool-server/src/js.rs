//! Text and arguments the way JavaScript handles them, where `kangentic_shared_domain::js` has no helper.

use kangentic_shared_domain::js::{first_units, length};
use serde_json::{Map, Value};

/// `text.slice(0, units)`. Half an emoji becomes U+FFFD, because Rust text cannot hold one.
pub(crate) fn cut(text: &str, units: usize) -> String {
    let kept = first_units(text, units);
    let mut cut = kept.to_owned();
    if kept.len() < text.len() && length(kept) < units {
        cut.push(char::REPLACEMENT_CHARACTER);
    }
    cut
}

/// The arguments of a call, read by name.
pub(crate) trait Arguments {
    /// The text under `name`, when there is one.
    fn text(&self, name: &str) -> Option<&str>;
}

impl Arguments for Map<String, Value> {
    fn text(&self, name: &str) -> Option<&str> {
        self.get(name).and_then(Value::as_str)
    }
}
