//! The user agent a pane presents.

use kangentic_shared_domain::js;

const TOKEN: &str = " Electron/";

/// Takes the `Electron/` token out, because some web application firewalls answer it with a block page.
/// WebView2 sends no such token, so on Windows this changes nothing.
#[must_use]
pub fn strip_electron_token(user_agent: &str) -> String {
    let mut from = 0;
    while let Some(found) = user_agent[from..].find(TOKEN) {
        let start = from + found;
        let version = start + TOKEN.len();
        let rest = &user_agent[version..];
        let length = rest.find(js::is_space).unwrap_or(rest.len());
        if length > 0 {
            return format!("{}{}", &user_agent[..start], &rest[length..]);
        }
        from = version;
    }
    user_agent.to_owned()
}
