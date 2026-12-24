//! `parseStringList` of `src/main/db/string-list.ts`. `app-config` owns that file and uses this crate, so it takes
//! the function from here.

use serde_json::Value;

use crate::js::parse_json;

/// Reads a stored JSON list of texts. An entry that is no text is left out, and a text that is no list is empty.
#[must_use]
pub fn parse_string_list(raw: Option<&str>) -> Vec<String> {
    let Some(Ok(Value::Array(entries))) = raw.map(parse_json) else {
        return Vec::new();
    };
    entries
        .into_iter()
        .filter_map(|entry| match entry {
            Value::String(text) => Some(text),
            _ => None,
        })
        .collect()
}
