//! An error report as the Sentry SDK builds it. It stays JSON, because the SDK puts more in it than this
//! code knows, and all of that has to come through as it was.

use serde_json::{Map, Value};

pub type ErrorEvent = Map<String, Value>;

/// The start of the names the crash handler's own notes have in a report.
pub(crate) const CRASHPAD_KEY_PREFIX: &str = "crashpad.";

/// `event.tags?.[name]`, when it is text.
pub(crate) fn tag<'a>(event: &'a ErrorEvent, name: &str) -> Option<&'a str> {
    event.get("tags")?.get(name)?.as_str()
}

pub(crate) fn context<'a>(event: &'a ErrorEvent, name: &str) -> Option<&'a ErrorEvent> {
    event.get("contexts")?.get(name)?.as_object()
}

pub(crate) fn context_mut<'a>(event: &'a mut ErrorEvent, name: &str) -> Option<&'a mut ErrorEvent> {
    event.get_mut("contexts")?.get_mut(name)?.as_object_mut()
}

/// Changes `event.tags` or `event.contexts` in its place. An event without one gets it at its end.
pub(crate) fn edit_members(event: &mut ErrorEvent, name: &str, edit: impl FnOnce(&mut ErrorEvent)) {
    let mut members = match event.get_mut(name) {
        Some(Value::Object(members)) => std::mem::take(members),
        _ => Map::new(),
    };
    edit(&mut members);
    event.insert(name.to_owned(), Value::Object(members));
}

/// Takes out the crash handler's own notes, which describe the program that crashed.
pub(crate) fn drop_crashpad_notes(event: &mut ErrorEvent) {
    if let Some(electron) = context_mut(event, "electron") {
        electron.retain(|name, _| !name.starts_with(CRASHPAD_KEY_PREFIX));
    }
}
