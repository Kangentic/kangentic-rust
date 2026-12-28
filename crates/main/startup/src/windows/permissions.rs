//! What a page may ask of the browser engine (`permission-policy.ts`). Anything not named is refused.

/// `isFirstPartyPermissionAllowed(permission)`: the app's own pages. `media` is the microphone of the dictation.
#[must_use]
pub fn is_first_party_permission_allowed(permission: &str) -> bool {
    matches!(
        permission,
        "media" | "clipboard-read" | "clipboard-sanitized-write" | "local-fonts"
    )
}

/// `isEmbeddedBrowserPermissionAllowed(permission)`: a page in a Browser pane, which can be any site. It may write to
/// the clipboard after a click, and never read it.
#[must_use]
pub fn is_embedded_browser_permission_allowed(permission: &str) -> bool {
    permission == "clipboard-sanitized-write"
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn allows_what_the_original_allows() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "permissions") {
            let permission: String = case.argument(0);
            case.assert_returns(&[
                is_first_party_permission_allowed(&permission),
                is_embedded_browser_permission_allowed(&permission),
            ]);
        }
    }
}
