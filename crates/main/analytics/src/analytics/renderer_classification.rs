//! Whose page a crash report is about: the app's own, a Browser pane's, or the artifact viewer's.

use std::collections::HashSet;
use std::sync::{Mutex, PoisonError};

pub const BROWSER_GUEST_RENDERER_NAME: &str = "browser-guest";
pub const ARTIFACT_VIEWER_RENDERER_NAME: &str = "artifact-viewer";

/// The type a page embedded in the app has.
const EMBEDDED_PAGE_TYPE: &str = "webview";

/// Remembers which pages are not the app's own. A mark stays after the page is closed, because the
/// report of its crash comes later.
#[derive(Debug, Default)]
pub struct RendererClassification {
    browser_guests: Mutex<HashSet<u32>>,
    artifact_viewers: Mutex<HashSet<u32>>,
}

impl RendererClassification {
    pub fn mark_browser_guest(&self, page_id: u32) {
        let mut guests = self
            .browser_guests
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        guests.insert(page_id);
    }

    pub fn mark_artifact_viewer(&self, page_id: u32) {
        let mut viewers = self
            .artifact_viewers
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        viewers.insert(page_id);
    }

    /// The name for a page that is not the app's own. A closed page can answer neither its id nor its
    /// type, which is `None` here.
    #[must_use]
    pub fn renderer_name(
        &self,
        page_id: Option<u32>,
        page_type: Option<&str>,
    ) -> Option<&'static str> {
        let marked = |marks: &Mutex<HashSet<u32>>| {
            let marks = marks.lock().unwrap_or_else(PoisonError::into_inner);
            page_id.is_some_and(|id| marks.contains(&id))
        };
        if marked(&self.artifact_viewers) {
            Some(ARTIFACT_VIEWER_RENDERER_NAME)
        } else if page_type == Some(EMBEDDED_PAGE_TYPE) || marked(&self.browser_guests) {
            Some(BROWSER_GUEST_RENDERER_NAME)
        } else {
            None
        }
    }
}
