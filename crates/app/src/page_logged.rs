//! The one message of the page that `lib.rs` does not take, because the original's tests have no core to log to. And what goes with
//! an error that nobody caught.

use kangentic_core_link::Request;
use kangentic_shared_types::{CrashRecord, SeenByCore};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A line that a page wrote to its console, for the core's log. `level` is the browser's word for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageLogged {
    pub level: String,
    pub text: String,
}

impl Request for PageLogged {
    const NAME: &'static str = "window.logged";
    type Answer = ();
}

/// These stand beside the facts of a crash on its way to the core. The file of the crash has no place for them.
const WINDOW_KIND: &str = "windowKind";
const SEEN_BY_CORE: &str = SeenByCore::MEMBER;

#[cfg(any(target_family = "wasm", test))]
fn give(record: &mut CrashRecord, name: &str, value: Value) {
    let context = record.context.get_or_insert_default();
    context.insert(name.to_owned(), value);
}

/// Takes it out again, so that the record is as it was.
#[cfg(not(target_family = "wasm"))]
fn take(record: &mut CrashRecord, name: &str) -> Option<Value> {
    let context = record.context.as_mut()?;
    let value = context.shift_remove(name)?;
    if context.is_empty() {
        record.context = None;
    }
    Some(value)
}

/// Says which window the page is in: `main`, or what a window beside it is for.
#[cfg(any(target_family = "wasm", test))]
pub fn give_window_kind(record: &mut CrashRecord, kind: &str) {
    give(record, WINDOW_KIND, kind.into());
}

#[cfg(not(target_family = "wasm"))]
pub fn take_window_kind(record: &mut CrashRecord) -> Option<String> {
    take(record, WINDOW_KIND)?.as_str().map(str::to_owned)
}

/// Says that the error is the core's own answer to a question, which the core has looked at already.
#[cfg(any(target_family = "wasm", test))]
pub fn give_seen_by_core(record: &mut CrashRecord) {
    give(record, SEEN_BY_CORE, true.into());
}

#[cfg(not(target_family = "wasm"))]
pub fn take_seen_by_core(record: &mut CrashRecord) -> bool {
    take(record, SEEN_BY_CORE).is_some()
}
