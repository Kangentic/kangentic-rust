//! How `command-builder.ts` puts Claude's settings files on top of each other.
//!
//! The files are the user's, so any value can be of any kind, and each is treated as the original's JavaScript does.

use serde_json::{Map, Value};

use crate::is_truthy;

pub(crate) type Record = Map<String, Value>;

/// The value, unless JavaScript counts it as false.
pub(super) fn truthy(value: Option<&Value>) -> Option<&Value> {
    value.filter(|value| is_truthy(value))
}

/// `{ ...value }`
pub(super) fn spread(value: Option<&Value>) -> Record {
    match value {
        Some(Value::Object(members)) => members.clone(),
        Some(value) => {
            let items = items_of(value).unwrap_or_default().into_iter().enumerate();
            items
                .map(|(index, item)| (index.to_string(), item))
                .collect()
        }
        None => Record::new(),
    }
}

/// `[...value]`, or `None` for a value JavaScript throws on.
pub(super) fn items_of(value: &Value) -> Option<Vec<Value>> {
    match value {
        Value::Array(items) => Some(items.clone()),
        Value::String(text) => Some(
            text.chars()
                .map(|letter| letter.to_string().into())
                .collect(),
        ),
        _ => None,
    }
}

/// `[...new Set([...base, ...overlay])]`. Two lists or objects are never the same one.
fn union(base: &[Value], overlay: &[Value]) -> Value {
    let is_same = |one: &Value, other: &Value| match (one, other) {
        // JavaScript has one kind of number, so `1` and `1.0` are the same.
        (Value::Number(one), Value::Number(other)) => one.as_f64() == other.as_f64(),
        (Value::Array(_) | Value::Object(_), _) => false,
        _ => one == other,
    };
    let mut all: Vec<Value> = Vec::new();
    for value in base.iter().chain(overlay) {
        if !all.iter().any(|known| is_same(known, value)) {
            all.push(value.clone());
        }
    }
    Value::Array(all)
}

/// A settings file over another: its keys replace the other's, and two lists become one.
pub(super) fn overlay_layer(base: &Record, overlay: Record) -> Record {
    let mut merged = base.clone();
    for (key, value) in overlay {
        let value = match (base.get(&key), &value) {
            (Some(Value::Array(below)), Value::Array(above)) => union(below, above),
            _ => value,
        };
        merged.insert(key, value);
    }
    merged
}

/// The hooks of both, those of `base` first. `None` when an event's entries are no list, on which the original drops the
/// whole upper file.
fn merge_hooks(base: Option<&Value>, overlay: Option<&Value>) -> Option<Record> {
    let (Some(base), Some(overlay)) = (truthy(base), truthy(overlay)) else {
        return Some(spread(truthy(base).or(truthy(overlay))));
    };
    let mut merged = spread(Some(base));
    for (event, above) in spread(Some(overlay)) {
        let mut entries = match truthy(merged.get(&event)) {
            Some(below) => items_of(below)?,
            None => Vec::new(),
        };
        entries.extend(items_of(&above)?);
        merged.insert(event, Value::Array(entries));
    }
    Some(merged)
}

/// The permissions of both, with an `allow` and a `deny` that are lists. `None` when neither has any.
fn merge_permissions(base: Option<&Value>, overlay: Option<&Value>) -> Option<Record> {
    if truthy(base).is_none() && truthy(overlay).is_none() {
        return None;
    }
    let mut merged = overlay_layer(&spread(base), spread(overlay));
    for key in ["allow", "deny"] {
        if !merged.get(key).is_some_and(Value::is_array) {
            merged.insert(key.to_owned(), Value::Array(Vec::new()));
        }
    }
    Some(merged)
}

/// `.claude/settings.json` under `.claude/settings.local.json`.
pub(super) fn with_local_settings(base: Record, local: Record) -> Record {
    let (mut below, mut above) = (base.clone(), local);
    let mut taken = |key: &str| (below.shift_remove(key), above.shift_remove(key));
    let (base_hooks, local_hooks) = taken("hooks");
    let (base_permissions, local_permissions) = taken("permissions");
    let Some(hooks) = merge_hooks(base_hooks.as_ref(), local_hooks.as_ref()) else {
        return base;
    };
    let mut merged = overlay_layer(&below, above);
    merged.insert("hooks".to_owned(), Value::Object(hooks));
    if let Some(permissions) =
        merge_permissions(base_permissions.as_ref(), local_permissions.as_ref())
    {
        merged.insert("permissions".to_owned(), Value::Object(permissions));
    }
    merged
}

/// The settings with what the user allowed in a worktree while an agent ran there.
pub(super) fn with_granted_permissions(mut settings: Record, granted: Option<&Value>) -> Record {
    let granted = truthy(granted);
    let merged =
        granted.and_then(|granted| merge_permissions(settings.get("permissions"), Some(granted)));
    if let Some(permissions) = merged {
        settings.insert("permissions".to_owned(), Value::Object(permissions));
    }
    settings
}

/// Claude takes neither of these two modes from a file of the project. The app hands it those files through
/// `--settings`, which Claude trusts, so the mode is dropped here.
pub(super) fn without_refused_default_mode(mut settings: Record) -> Record {
    if let Some(Value::Object(permissions)) = settings.get_mut("permissions") {
        let mode = permissions.get("defaultMode").and_then(Value::as_str);
        if matches!(mode, Some("auto" | "bypassPermissions")) {
            permissions.shift_remove("defaultMode");
        }
    }
    settings
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::union;

    #[test]
    fn keeps_one_of_a_number_written_in_two_ways() {
        let both = union(&[json!(1), json!("a")], &[json!(1.0), json!("a")]);
        assert_eq!(both, json!([1, "a"]));
    }
}
