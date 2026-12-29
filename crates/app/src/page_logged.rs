//! The one message of the page that `lib.rs` does not take, because the original's tests have no core to log to. And what goes with
//! an error that nobody caught.

use kangentic_core_link::Request;
use kangentic_shared_types::CrashRecord;
use serde::{Deserialize, Serialize};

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

/// Stands beside the facts of a crash on its way to the core. The file of the crash has no place for it.
const WINDOW_KIND: &str = "windowKind";

/// Says which window the page is in: `main`, or what a window beside it is for.
#[cfg(any(target_family = "wasm", test))]
pub fn give_window_kind(record: &mut CrashRecord, kind: &str) {
    let context = record.context.get_or_insert_default();
    context.insert(WINDOW_KIND.to_owned(), kind.into());
}

/// Takes it out again, so that the record is as it was.
#[cfg(not(target_family = "wasm"))]
pub fn take_window_kind(record: &mut CrashRecord) -> Option<String> {
    let context = record.context.as_mut()?;
    let kind = context.shift_remove(WINDOW_KIND)?;
    if context.is_empty() {
        record.context = None;
    }
    kind.as_str().map(str::to_owned)
}
