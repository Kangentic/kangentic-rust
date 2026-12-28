//! Obsidian: the notes of a vault, or the checkboxes in them. A vault is a folder on this computer, so
//! there is no service and no sign-in.

mod adapter;
mod checklist;
mod embeds;
mod frontmatter;
mod markdown_text;
mod notes;
mod reader;
#[cfg(test)]
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../../shared/src/testing.rs"]
mod testing;
#[cfg(test)]
mod tests;
mod vault;

// The modules name these as `crate::error`.
use kangentic_boards_shared::{answer, error, js, outside, shared};

use regex::Regex;

pub use adapter::{ObsidianAdapter, URL_PARSER};
pub use vault::{SystemVaultFiles, VaultEntry, VaultEntryKind, VaultFileStats, VaultFiles};

use crate::js::{SPACE, pattern};

/// A pattern of the original. `\s` and `ANY` match what `\s` and `.` do in JavaScript.
fn js_pattern(source: &str) -> Regex {
    pattern(
        &source
            .replace(r"\s", SPACE)
            .replace("ANY", r"[^\n\r\u{2028}\u{2029}]"),
    )
}
