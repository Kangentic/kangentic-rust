//! Reads what a script printed: `parse-output.ts`. Every refusal names the item, because the user wrote
//! the script.

use std::collections::HashSet;

use jiff::tz::TimeZone;
use serde::Serialize;
use serde_json::Value;

use crate::answer::parse_json;
use crate::error::BoardError;
use crate::js::{to_iso_string, trim};
use crate::js_date::parse_date;

const MAX_ITEMS: usize = 500;

/// `ScriptImportItem`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ScriptImportItem {
    pub(super) id: String,
    pub(super) title: String,
    pub(super) body: String,
    pub(super) labels: Vec<String>,
    pub(super) updated_at: Option<String>,
}

/// `parseScriptOutput`. A date with no zone is in `zone`.
pub(super) fn parse_script_output(
    stdout: &str,
    zone: &TimeZone,
) -> Result<Vec<ScriptImportItem>, BoardError> {
    let text = trim(stdout.strip_prefix('\u{FEFF}').unwrap_or(stdout));
    let Ok(Value::Array(printed)) = parse_json(text) else {
        return Err(BoardError::refusal(
            "The script did not print a JSON array.",
        ));
    };
    if printed.len() > MAX_ITEMS {
        let refusal = format!("The script printed more than {MAX_ITEMS} items.");
        return Err(BoardError::Refusal(refusal));
    }
    let mut seen = HashSet::new();
    let mut items = Vec::with_capacity(printed.len());
    for (index, entry) in printed.iter().enumerate() {
        let item = read_item(entry, zone)
            .map_err(|problem| BoardError::Refusal(format!("Item {} {problem}", index + 1)))?;
        if !seen.insert(item.id.clone()) {
            let refusal = format!("The script printed the id {} twice.", item.id);
            return Err(BoardError::Refusal(refusal));
        }
        items.push(item);
    }
    Ok(items)
}

/// An item, or what is wrong with it.
fn read_item(entry: &Value, zone: &TimeZone) -> Result<ScriptImportItem, &'static str> {
    if !entry.is_object() {
        return Err("is not an object with an id and a title.");
    }
    let required = |key: &str, missing| {
        let text = trim(entry[key].as_str().unwrap_or_default());
        Some(text.to_owned())
            .filter(|text| !text.is_empty())
            .ok_or(missing)
    };
    Ok(ScriptImportItem {
        id: required("id", "is missing an id.")?,
        title: required("title", "is missing a title.")?,
        body: match &entry["body"] {
            Value::Null => String::new(),
            Value::String(body) => body.clone(),
            _ => return Err("has a body that is not text."),
        },
        labels: read_labels(&entry["labels"]).ok_or("has labels that are not a list of text.")?,
        updated_at: match &entry["updatedAt"] {
            Value::Null => None,
            written => Some(
                written
                    .as_str()
                    .and_then(|written| parse_date(written, zone))
                    .and_then(to_iso_string)
                    .ok_or("has an updatedAt that is not a date.")?,
            ),
        },
    })
}

fn read_labels(written: &Value) -> Option<Vec<String>> {
    let written = match written {
        Value::Null => return Some(Vec::new()),
        written => written.as_array()?,
    };
    let mut labels: Vec<String> = Vec::new();
    for label in written {
        let label = trim(label.as_str()?);
        if label.is_empty() {
            return None;
        }
        if !labels.iter().any(|known| known == label) {
            labels.push(label.to_owned());
        }
    }
    Some(labels)
}
