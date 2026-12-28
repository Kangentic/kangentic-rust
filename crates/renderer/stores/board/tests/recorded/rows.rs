//! The short form a recording writes a task, a column, a session or an automation in: what differs from the
//! plain row in the recording `bases`. `fixtures/record/rows.ts` is the other half.

use std::sync::LazyLock;

use serde_json::{Map, Value, json};

static BASES: LazyLock<Value> = LazyLock::new(|| {
    let recording: Value = serde_json::from_str(include_str!("../../fixtures/bases.json")).unwrap();
    recording["cases"][0]["input"][0].clone()
});

fn kind_of(row: &Map<String, Value>) -> Option<&'static str> {
    let has = |first: &str, second: &str| row.contains_key(first) && row.contains_key(second);
    if has("worktree_path", "display_id") {
        Some("task")
    } else if has("auto_spawn", "is_ghost") {
        Some("lane")
    } else if has("startedAt", "cwd") {
        Some("session")
    } else if has("text_match_source", "swimlane_id") {
        Some("automation")
    } else {
        None
    }
}

/// The whole rows, wherever a short one is in the value.
pub fn grow(value: Value) -> Value {
    match value {
        Value::Array(items) => items.into_iter().map(grow).collect(),
        Value::Object(mut members) => {
            for wrapper in ["$map", "$set"] {
                if let Some(inner) = members.shift_remove(wrapper) {
                    return grow(inner);
                }
            }
            let Some(kind) = members.shift_remove("$row") else {
                return members
                    .into_iter()
                    .map(|(key, member)| (key, grow(member)))
                    .collect();
            };
            let mut row = BASES[kind.as_str().unwrap()].as_object().unwrap().clone();
            let missing = members.shift_remove("$missing").unwrap_or_default();
            for key in missing.as_array().into_iter().flatten() {
                row.shift_remove(key.as_str().unwrap());
            }
            row.extend(members);
            Value::Object(row)
        }
        other => other,
    }
}

/// The short rows, wherever a whole one is in the value.
pub fn shrink(value: Value) -> Value {
    match value {
        Value::Array(items) => items.into_iter().map(shrink).collect(),
        Value::Object(members) => {
            let Some(kind) = kind_of(&members) else {
                return members
                    .into_iter()
                    .map(|(key, member)| (key, shrink(member)))
                    .collect();
            };
            let base = &BASES[kind];
            let mut row = Map::from_iter([
                ("$row".to_owned(), Value::from(kind)),
                ("id".to_owned(), members["id"].clone()),
            ]);
            let missing: Vec<&String> = base
                .as_object()
                .unwrap()
                .keys()
                .filter(|key| !members.contains_key(*key))
                .collect();
            if !missing.is_empty() {
                row.insert("$missing".to_owned(), json!(missing));
            }
            row.extend(
                members
                    .into_iter()
                    .filter(|(key, member)| key != "id" && base.get(key) != Some(member)),
            );
            Value::Object(row)
        }
        other => other,
    }
}
