//! An agent's conversation: its events, the edits in its tool calls, and the text an agent reads it as.

mod event;
mod tool_diff;
mod transcript;

pub use event::*;
pub use tool_diff::*;
pub use transcript::*;

use crate::js;

/// How much of a transcript one page of older history reads.
pub const HISTORY_PAGE_BYTES: u64 = 8 * 1024 * 1024;
/// How many of those pages stay loaded.
pub const HISTORY_WINDOW_MAX_PAGES: u64 = 8;
pub const HISTORY_WINDOW_MAX_BYTES: u64 = HISTORY_PAGE_BYTES * HISTORY_WINDOW_MAX_PAGES;

fn format_bytes(bytes: u64) -> String {
    let megabytes = bytes as f64 / (1024.0 * 1024.0);
    if megabytes >= 1.0 {
        format!("{} MB", js::to_fixed(megabytes, 1))
    } else {
        format!("{} KB", js::round(bytes as f64 / 1024.0).max(1.0))
    }
}

/// What stands in a transcript for the part that was not read.
#[must_use]
pub fn truncation_notice_text(omitted_bytes: u64, total_bytes: u64) -> String {
    format!(
        "Earlier {} of this conversation are not shown (the transcript is {}).",
        format_bytes(omitted_bytes),
        format_bytes(total_bytes)
    )
}
