//! The Browser pane: who owns it, where its sign-ins are kept, its zoom and its links.

mod automation_config;
mod guest_shortcuts;
mod owner;
mod partition;
mod zoom;

pub use automation_config::*;
pub use guest_shortcuts::*;
pub use owner::*;
pub use partition::*;
pub use zoom::*;

use kangentic_shared_types::BrowserCrashKind;
use url::Url;

/// What to tell the user about a page that stopped, from Chromium's reason.
#[must_use]
pub fn browser_crash_kind(reason: Option<&str>) -> BrowserCrashKind {
    match reason {
        Some("oom" | "memory-eviction") => BrowserCrashKind::OutOfMemory,
        _ => BrowserCrashKind::Crashed,
    }
}

/// The schemes a link in a terminal may have.
pub const TERMINAL_LINK_SCHEMES: [&str; 2] = ["http:", "https:"];
/// The schemes the system may open a link of.
pub const EXTERNAL_OPEN_SCHEMES: [&str; 3] = ["http:", "https:", "mailto:"];
/// The schemes the Browser pane may open.
pub const EMBEDDED_BROWSER_SCHEMES: [&str; 2] = ["http:", "https:"];

/// Whether the text is a full address with one of the schemes. A scheme ends in a colon: `https:`.
#[must_use]
pub fn is_allowed_external_url(raw_url: &str, allowed_schemes: &[&str]) -> bool {
    Url::parse(raw_url).is_ok_and(|url| {
        allowed_schemes
            .iter()
            .any(|allowed| allowed.strip_suffix(':') == Some(url.scheme()))
    })
}
