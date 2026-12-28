//! Which browser the panes run, for an agent to name in its report.

use kangentic_shared_domain::js;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserEngine {
    pub chromium: String,
    pub chromium_major: Option<u32>,
    pub electron: String,
    pub location: &'static str,
    pub note: String,
}

/// `chromium` is the version of the browser that draws the panes, WebView2's on Windows. `electron` is
/// `None` in the port, which says `unknown` where the original names Electron's version.
#[must_use]
pub fn browser_engine(chromium: Option<&str>, electron: Option<&str>) -> BrowserEngine {
    let chromium = chromium.unwrap_or("unknown");
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a version's first number is small and positive"
    )]
    let chromium_major = js::parse_int(chromium).map(|major| major as u32);
    let label = chromium_major.map_or_else(
        || "an unknown Chromium".to_owned(),
        |major| format!("Chromium {major}"),
    );
    BrowserEngine {
        chromium: chromium.to_owned(),
        chromium_major,
        electron: electron.unwrap_or("unknown").to_owned(),
        location: "local",
        note: format!(
            "The pane runs {label}, which can trail Chrome stable. When a result depends on recent browser \
             behavior (focus, sandboxed frames, permissions, a new CSS or API feature), say which Chromium you \
             checked on and ask the user to confirm in their own browser."
        ),
    }
}
