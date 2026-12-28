//! Reads, merges and compares settings as JSON.
//!
//! A `ConfigPatch` holds such JSON. A key path is `terminal.fontSize`.

use serde_json::{Map, Value};

use crate::js;

/// The value at a key path. A list takes a place in it as a key: `windows.0`.
#[must_use]
pub fn get_nested_value<'a>(object: &'a Map<String, Value>, key_path: &str) -> Option<&'a Value> {
    let mut parts = key_path.split('.');
    let first = object.get(parts.next()?)?;
    parts.try_fold(first, member)
}

fn member<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    match value {
        Value::Object(members) => members.get(key),
        Value::Array(items) => items.get(list_place(key)?),
        _ => None,
    }
}

fn list_place(key: &str) -> Option<usize> {
    let plain = js::is_digits(key) && (key == "0" || !key.starts_with('0'));
    plain.then(|| key.parse().ok()).flatten()
}

/// Whether the key path leads to a value, `null` included.
#[must_use]
pub fn has_nested_key(object: &Map<String, Value>, key_path: &str) -> bool {
    get_nested_value(object, key_path).is_some()
}

/// Removes the key at the path, and then every object or list above it that is left empty.
///
/// As in the original, a list keeps the place it lost. JSON has `null` there.
pub fn remove_nested_key(object: &mut Map<String, Value>, key_path: &str) {
    let parts: Vec<&str> = key_path.split('.').collect();
    remove_at(object, &parts);
}

/// Returns whether the object is left empty, so it can go too.
fn remove_at(object: &mut Map<String, Value>, parts: &[&str]) -> bool {
    let [key, rest @ ..] = parts else {
        return false;
    };
    let is_removed = rest.is_empty()
        || object
            .get_mut(*key)
            .is_some_and(|child| remove_in(child, rest));
    if !is_removed {
        return false;
    }
    // Not `remove`, which moves the last key into the gap.
    object.shift_remove(*key);
    object.is_empty()
}

fn remove_in(value: &mut Value, parts: &[&str]) -> bool {
    match value {
        Value::Object(members) => remove_at(members, parts),
        Value::Array(items) => remove_in_list(items, parts),
        _ => false,
    }
}

fn remove_in_list(items: &mut [Value], parts: &[&str]) -> bool {
    let [key, rest @ ..] = parts else {
        return false;
    };
    let Some(item) = list_place(key).and_then(|place| items.get_mut(place)) else {
        return rest.is_empty() && items.is_empty();
    };
    let is_removed = rest.is_empty() || remove_in(item, rest);
    if is_removed {
        *item = Value::Null;
    }
    is_removed && items.len() == 1
}

/// An object with no object or list in it, such as the CLI path of each agent.
fn is_flat_map(value: &Value) -> bool {
    value
        .as_object()
        .is_some_and(|members| members.values().all(|item| !is_object_or_list(item)))
}

fn is_object_or_list(value: &Value) -> bool {
    matches!(value, Value::Object(_) | Value::Array(_))
}

/// How [`deep_merge`] treats an object that maps names to values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeepMergeOptions<'a> {
    /// An object with only plain values in it replaces another such object whole, so a key can be removed.
    pub replace_flat_maps: bool,
    /// The key paths of objects that are always replaced whole.
    pub dictionary_paths: &'a [&'a str],
}

impl Default for DeepMergeOptions<'_> {
    fn default() -> Self {
        Self {
            replace_flat_maps: true,
            dictionary_paths: &[],
        }
    }
}

/// `target` with the values of `source` over it, object by object. A list is replaced whole.
#[must_use]
pub fn deep_merge(
    target: Map<String, Value>,
    source: &Map<String, Value>,
    options: DeepMergeOptions<'_>,
) -> Map<String, Value> {
    merge_at(target, source, options, "")
}

fn merge_at(
    target: Map<String, Value>,
    source: &Map<String, Value>,
    options: DeepMergeOptions<'_>,
    current_path: &str,
) -> Map<String, Value> {
    let mut result = target;
    for (key, value) in source {
        // JavaScript sets the object's prototype here, which JSON does not show.
        if key == "__proto__" && !result.contains_key(key) {
            continue;
        }
        let merged = match (value, result.get_mut(key)) {
            // JavaScript calls `null` an object too, so merging into one starts from an empty object.
            (Value::Object(members), Some(held)) if held.is_null() || is_object_or_list(held) => {
                let path = if current_path.is_empty() {
                    key.clone()
                } else {
                    format!("{current_path}.{key}")
                };
                let replaced = options.dictionary_paths.contains(&path.as_str())
                    || (options.replace_flat_maps && is_flat_map(value) && is_flat_map(held));
                if replaced {
                    value.clone()
                } else {
                    Value::Object(merge_at(into_members(held.take()), members, options, &path))
                }
            }
            _ => value.clone(),
        };
        result.insert(key.clone(), merged);
    }
    in_javascript_order(result)
}

/// `{ ...value }`: a list becomes an object with the places as keys.
fn into_members(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(members) => members,
        Value::Array(items) => items
            .into_iter()
            .enumerate()
            .map(|(place, item)| (place.to_string(), item))
            .collect(),
        _ => Map::new(),
    }
}

/// An object keeps keys that are whole numbers in front, and a label can be one.
fn in_javascript_order(members: Map<String, Value>) -> Map<String, Value> {
    if !members.keys().any(|key| js::is_digits(key)) {
        return members;
    }
    js::in_property_order(&members)
        .into_iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

/// [`deep_merge`] for settings: a file over the defaults, or a project's settings over the global ones.
#[must_use]
pub fn deep_merge_config(
    base: Map<String, Value>,
    overrides: &Map<String, Value>,
) -> Map<String, Value> {
    deep_merge(
        base,
        overrides,
        DeepMergeOptions {
            replace_flat_maps: false,
            dictionary_paths: &["workspaceByProject", "boardPrompts"],
        },
    )
}

/// Whether two values hold the same, whatever the order of their keys.
///
/// The left side decides whether both are lists, which is a kept quirk of the original. So an object equals a
/// list that has the same values under the same places, and an empty object an empty list, but not the other
/// way round.
#[must_use]
pub fn deep_equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Array(left), Value::Array(right)) => {
            left.len() == right.len()
                && left
                    .iter()
                    .zip(right)
                    .all(|(left, right)| deep_equal(left, right))
        }
        (Value::Object(left), Value::Object(_) | Value::Array(_)) => {
            let right_size = match right {
                Value::Array(items) => items.len(),
                _ => right.as_object().map_or(0, Map::len),
            };
            left.len() == right_size
                && left.iter().all(|(key, value)| {
                    member(right, key).is_some_and(|other| deep_equal(value, other))
                })
        }
        (Value::Number(left), Value::Number(right)) => left.as_f64() == right.as_f64(),
        _ => left == right,
    }
}
