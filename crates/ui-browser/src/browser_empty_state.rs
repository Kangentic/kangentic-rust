//! What a pane with no address shows.

use kangentic_shared_domain::js::trim;
use url::Url;

/// The address a person typed as a full one, with `http://` before a bare host. `None` when it is empty or
/// cannot be read.
#[must_use]
pub fn normalize_url(input: &str) -> Option<String> {
    let typed = trim(input);
    if typed.is_empty() {
        return None;
    }
    let starts_with = |scheme: &str| {
        typed
            .get(..scheme.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    };
    let parsed = if starts_with("http://") || starts_with("https://") {
        Url::parse(typed)
    } else {
        Url::parse(&format!("http://{typed}"))
    };
    parsed.ok().map(String::from)
}
