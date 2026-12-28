//! What the address and the recordings say to show. The pages of `ui-stats` use it too.

use serde::de::DeserializeOwned;
use serde_json::Value;

/// A recorded input without what was `undefined` in it.
pub fn plain(value: Value) -> Value {
    let is_missing = |member: &Value| member["$js"] == "undefined";
    match value {
        Value::Object(members) => {
            let members = members
                .into_iter()
                .filter(|(_, member)| !is_missing(member));
            Value::Object(
                members
                    .map(|(name, member)| (name, plain(member)))
                    .collect(),
            )
        }
        Value::Array(items) => Value::Array(items.into_iter().map(plain).collect()),
        other => other,
    }
}

/// What the address says after `&<name>=`.
pub fn of_address(name: &str) -> Option<String> {
    let search = web_sys::window().and_then(|window| window.location().search().ok())?;
    let value = search
        .split('&')
        .find_map(|part| part.strip_prefix(name)?.strip_prefix('='));
    value.map(|value| value.replace("%20", " ").replace("%2C", ","))
}

pub fn case_index() -> usize {
    of_address("case")
        .and_then(|index| index.parse().ok())
        .unwrap_or_default()
}

/// The input of the case that `&case=<index>` of the address names, or of the first.
pub fn case_of_address<Case: DeserializeOwned>(recording: &str) -> Option<Case> {
    let index = case_index();
    let recording: Value = serde_json::from_str(recording).ok()?;
    let input = recording["cases"].get(index)?["input"].get(0)?;
    match serde_json::from_value(plain(input.clone())) {
        Ok(case) => Some(case),
        Err(error) => {
            web_sys::console::error_1(&error.to_string().into());
            None
        }
    }
}

/// The named cases of a recording whose inputs are a name and a state.
pub fn named_cases<Case: DeserializeOwned>(recording: &str) -> Vec<(String, Case)> {
    let recording: Value = serde_json::from_str(recording).unwrap_or_default();
    let cases = recording["cases"].as_array().into_iter().flatten();
    let read = |case: &Value| {
        let name = case["input"][0].as_str()?.to_owned();
        let shown = serde_json::from_value(plain(case["input"][1].clone())).ok()?;
        Some((name, shown))
    };
    cases.filter_map(read).collect()
}
