//! Sizes of files: `lib/format-bytes.ts`.

use kangentic_shared_domain::js::to_fixed;
use kangentic_shared_types::Number;

/// `512 B`, `3 KB`, `1.3 MB`, `24 MB` or `1.50 GB`.
///
/// The original picks the unit before it rounds, so just under 1 MB is "1024 KB".
#[must_use]
pub fn format_bytes(bytes: f64) -> String {
    if bytes < 1024.0 {
        return format!("{} B", Number::new(bytes));
    }
    let megabytes = bytes / 1024.0 / 1024.0;
    if megabytes < 1.0 {
        format!("{} KB", to_fixed(bytes / 1024.0, 0))
    } else if megabytes < 1024.0 {
        format!(
            "{} MB",
            to_fixed(megabytes, if megabytes < 10.0 { 1 } else { 0 })
        )
    } else {
        format!("{} GB", to_fixed(megabytes / 1024.0, 2))
    }
}
