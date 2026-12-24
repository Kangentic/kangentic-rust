//! The script every page in the Browser pane gets before its own scripts run.
//!
//! It runs inside somebody else's page, so it stays JavaScript. It gives the page nothing of the app's, and
//! its one job is a sign-in page's passkey autofill: the app has no way to show it, so without the script
//! Windows draws "Choose a passkey" as the page opens. The page is told the feature is not there. A request
//! made anyway stays open until the page gives it up, and one a person clicks passes through.

/// The original's `suppressConditionalMediation`, as its bundler writes it.
const PASSKEY_SHIM: &str = include_str!("../scripts/passkey-shim.js");

/// The script for the page's own world: every frame of a pane, of its window, of a hidden page and of a
/// sign-in window.
#[must_use]
pub fn guest_page_script() -> String {
    format!("({})();", PASSKEY_SHIM.trim_end())
}

#[cfg(test)]
mod tests {
    use kangentic_port_fixtures::load;

    use super::*;

    #[test]
    fn is_the_originals_function_called_once() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "passkey-shim") {
            let script = guest_page_script();
            let function = script
                .strip_prefix('(')
                .and_then(|rest| rest.strip_suffix(")();"));
            case.assert_returns(&function);
        }
    }
}
