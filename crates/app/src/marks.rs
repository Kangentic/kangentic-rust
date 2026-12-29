//! When each step of a start was done, for `scripts/port-bench.mjs --start`. In any other start nothing is written.

use std::ffi::OsString;
use std::fs::OpenOptions;
use std::io::Write;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

/// Names the file the steps go to. The core has it from the window that starts it.
const FILE: &str = "KANGENTIC_START_MARKS";

fn file() -> Option<&'static OsString> {
    static NAMED: OnceLock<Option<OsString>> = OnceLock::new();
    NAMED.get_or_init(|| std::env::var_os(FILE)).as_ref()
}

/// Writes down that `step` is done now. The window and its core write to the same file, a line at a time.
pub fn mark(step: &str) {
    let Some(file) = file() else { return };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let line = format!("{step} {:.3}\n", now.as_secs_f64() * 1000.0);
    // A step that is missing in the file is missing in the table, which says so.
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(file) {
        // The table says so when a step is missing.
        let _ = file.write_all(line.as_bytes());
    }
}
