//! Reads one store of the page, whole or one part of it by a path, in a form that is safe to send.

use std::borrow::Cow;

use indexmap::IndexMap;
use serde::Serialize;
use serde_json::{Map, Value, json};

const MAX_DEPTH: usize = 6;
const MAX_ENTRIES: usize = 100;

/// A part of a store's state. The original's stores hold a `Map` or a `Set` in some places, and a path finds
/// other things in those than in an object or a list.
#[derive(Debug, Clone, PartialEq)]
pub enum StateValue {
    /// A text, a number, a yes or no, or nothing.
    Plain(Value),
    List(Vec<StateValue>),
    Set(Vec<StateValue>),
    Object(IndexMap<String, StateValue>),
    Map(IndexMap<String, StateValue>),
}

impl From<Value> for StateValue {
    fn from(value: Value) -> Self {
        match value {
            Value::Array(items) => Self::List(items.into_iter().map(Self::from).collect()),
            Value::Object(members) => {
                let member = |(name, value)| (name, Self::from(value));
                Self::Object(members.into_iter().map(member).collect())
            }
            plain => Self::Plain(plain),
        }
    }
}

/// `parseStatePath`: `a[0]["b"]` is `a`, `0` and `b`.
///
/// As in the original, a dot inside a quoted key parts it too.
#[must_use]
pub fn parse_state_path(path: &str) -> Vec<String> {
    let path = without_brackets(path, "[", "]", |part| {
        !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit())
    });
    let path = without_brackets(&path, "[\"", "\"]", |part| !part.contains('"'));
    let path = without_brackets(&path, "['", "']", |part| !part.contains('\''));
    let parts = path.split('.').filter(|part| !part.is_empty());
    parts.map(str::to_owned).collect()
}

/// Writes `.key` for each `key` between `open` and `close` that `is_key` takes.
fn without_brackets(path: &str, open: &str, close: &str, is_key: impl Fn(&str) -> bool) -> String {
    let mut written = String::new();
    let mut rest = path;
    while let Some(start) = rest.find(open) {
        let inside = &rest[start + open.len()..];
        let key = inside.find(close).map(|end| &inside[..end]);
        if let Some(key) = key.filter(|key| is_key(key)) {
            written.push_str(&rest[..start]);
            written.push('.');
            written.push_str(key);
            rest = &inside[key.len() + close.len()..];
        } else {
            // The next one can start inside this one.
            written.push_str(&rest[..=start]);
            rest = &rest[start + 1..];
        }
    }
    written.push_str(rest);
    written
}

/// `getByPath`: the part at this path, or `None` when there is none.
#[must_use]
pub fn get_by_path<'value>(
    value: &'value StateValue,
    path: &str,
) -> Option<Cow<'value, StateValue>> {
    let mut current = Cow::Borrowed(value);
    for key in parse_state_path(path) {
        current = match current {
            Cow::Borrowed(StateValue::Object(members) | StateValue::Map(members)) => {
                Cow::Borrowed(members.get(&key)?)
            }
            Cow::Borrowed(StateValue::List(items)) if key == "length" => {
                Cow::Owned(StateValue::Plain(json!(items.len())))
            }
            Cow::Borrowed(StateValue::List(items)) => {
                let place: usize = key.parse().ok()?;
                // `01` and `+1` name no item.
                Cow::Borrowed(items.get(place).filter(|_| place.to_string() == key)?)
            }
            Cow::Borrowed(StateValue::Set(_) | StateValue::Plain(_)) | Cow::Owned(_) => {
                return None;
            }
        };
    }
    Some(current)
}

/// `sanitizeForSerialization`: the value as JSON, cut where it is deep or long. A long object is not cut.
///
/// The original also writes a function by its name. A state here holds none.
#[must_use]
pub fn sanitize_for_serialization(value: &StateValue) -> Value {
    sanitize(value, 0)
}

fn sanitize(value: &StateValue, depth: usize) -> Value {
    if let StateValue::Plain(plain) = value {
        return plain.clone();
    }
    if depth >= MAX_DEPTH {
        return "[Truncated: max depth]".into();
    }
    let member =
        |(name, member): (&String, &StateValue)| (name.clone(), sanitize(member, depth + 1));
    match value {
        StateValue::Plain(plain) => plain.clone(),
        StateValue::Object(members) => Value::Object(members.iter().map(member).collect()),
        StateValue::Map(members) => {
            let mut kept: Map<String, Value> =
                members.iter().take(MAX_ENTRIES).map(member).collect();
            if members.len() > MAX_ENTRIES {
                let more = format!("{} more entries", members.len() - MAX_ENTRIES);
                kept.insert("_truncated".to_owned(), more.into());
            }
            Value::Object(kept)
        }
        StateValue::List(items) | StateValue::Set(items) => {
            let kept = items.iter().take(MAX_ENTRIES);
            let mut kept: Vec<Value> = kept.map(|item| sanitize(item, depth + 1)).collect();
            if items.len() > MAX_ENTRIES {
                kept.push(format!("[Truncated: {} more]", items.len() - MAX_ENTRIES).into());
            }
            Value::Array(kept)
        }
    }
}

/// What a store holds, or why it could not be read.
pub type ReadState<'stores> = Box<dyn Fn() -> Result<StateValue, String> + 'stores>;

/// The answer to one question about a store.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StoreStateResult {
    pub store: String,
    pub path: Option<String>,
    /// The names of all stores, sorted.
    pub available: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// `readStoreStateFrom`: one store out of `registry`, or the part of it at `path`.
#[must_use]
pub fn read_store_state_from(
    registry: &[(&str, ReadState<'_>)],
    store_name: &str,
    path: Option<&str>,
) -> StoreStateResult {
    let mut available: Vec<String> = registry
        .iter()
        .map(|(name, _)| (*name).to_owned())
        .collect();
    available.sort_unstable();
    let result = StoreStateResult {
        store: store_name.to_owned(),
        path: path.map(str::to_owned),
        available,
        value: None,
        error: None,
    };
    let Some((_, read)) = registry.iter().find(|(name, _)| *name == store_name) else {
        let registered = result.available.join(", ");
        let error = format!("Unknown store \"{store_name}\". Registered stores: {registered}.");
        return StoreStateResult {
            error: Some(error),
            ..result
        };
    };
    let state = match read() {
        Ok(state) => state,
        Err(reason) => {
            let error = format!("Failed to read store \"{store_name}\": {reason}");
            return StoreStateResult {
                error: Some(error),
                ..result
            };
        }
    };
    let Some(path) = path.filter(|path| !path.is_empty()) else {
        return StoreStateResult {
            path: None,
            value: Some(sanitize_for_serialization(&state)),
            ..result
        };
    };
    match get_by_path(&state, path) {
        Some(part) => StoreStateResult {
            value: Some(sanitize_for_serialization(&part)),
            ..result
        },
        None => StoreStateResult {
            error: Some(format!(
                "Path \"{path}\" not found in store \"{store_name}\"."
            )),
            ..result
        },
    }
}
