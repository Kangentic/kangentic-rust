//! A CLI's version, safe to send in a report.

use crate::js::{self, Pattern};

/// The first word of what `--version` printed when it looks like a version, or `unknown`.
#[must_use]
pub fn cli_version_tag(version: Option<&str>) -> &str {
    static CLI_VERSION: Pattern = Pattern::new(r"^v?\d[0-9A-Za-z._+-]{0,47}$");
    let first = version.and_then(|version| js::words(version).next());
    first
        .filter(|word| CLI_VERSION.matches(word))
        .unwrap_or("unknown")
}
