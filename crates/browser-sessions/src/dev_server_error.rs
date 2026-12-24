//! A dev server's error overlay, so an agent hears that the build is broken instead of looking at a page
//! that is not its app.

use kangentic_browser_driver::{EvaluateOptions, PageDriver};
use serde::{Deserialize, Serialize};

/// The page's own script. Vite draws its message inside a shadow root, so the page's text never holds it.
const OVERLAY_PROBE: &str = "(() => {
  const overlay = document.querySelector('vite-error-overlay');
  if (overlay) {
    const root = overlay.shadowRoot;
    const message = root && root.querySelector('.message-body');
    const file = root && root.querySelector('.file');
    return {
      kind: 'vite',
      message: message ? message.textContent.trim() : 'Vite reported a build error.',
      file: file ? file.textContent.trim() : null,
    };
  }
  // Next.js / webpack overlays render into a portal with a stable id.
  const nextOverlay = document.querySelector('nextjs-portal');
  if (nextOverlay) {
    return { kind: 'next', message: 'The Next.js dev overlay is showing a build or runtime error.', file: null };
  }
  return null;
})()";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DevServerKind {
    Vite,
    Next,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DevServerError {
    pub kind: DevServerKind,
    pub message: String,
    pub file: Option<String>,
}

/// `None` also when the page could not be asked. A missed overlay costs nothing, and a refusal here would
/// break a call that works.
pub async fn detect_dev_server_error(page: &PageDriver) -> Option<DevServerError> {
    let answer = page
        .evaluate(OVERLAY_PROBE, EvaluateOptions::default())
        .await
        .ok()?;
    serde_json::from_value(answer).ok()
}

#[must_use]
pub fn describe_dev_server_error(error: &DevServerError) -> String {
    let place = error
        .file
        .as_deref()
        .filter(|file| !file.is_empty())
        .map_or_else(String::new, |file| format!(" ({file})"));
    format!(
        "The dev server is showing a build error{place}, so the page is not rendering your app: {} Fix the build \
         (or wait for whoever is editing to fix it) and retry. If another agent is working in this same worktree, \
         the error may be theirs, not yours.",
        error.message
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_the_page_what_the_original_asks() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "dev-server-probe") {
            case.assert_returns(&OVERLAY_PROBE);
        }
    }
}
