//! Where each file's diff was scrolled to, and where a diff opens.

use std::cell::RefCell;
use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::js;
use crate::page_wide::page_wide;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffScrollPosition {
    pub scroll_top: f64,
    pub scroll_left: f64,
}

/// What the viewer does once a file's diff is there.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum DiffScrollAction {
    Restore { position: DiffScrollPosition },
    RevealLineInCenter { line_number: u32 },
    ScrollToTop,
}

/// The key of one file in one viewer.
#[must_use]
pub fn make_diff_scroll_key(scroll_key: &str, file_path: &str) -> String {
    format!("{scroll_key}:{file_path}")
}

/// The scroll positions of this page. They are gone after a restart.
#[derive(Debug, Default)]
pub struct DiffScrollMemory {
    positions: RefCell<HashMap<String, DiffScrollPosition>>,
}
page_wide!(DiffScrollMemory);

impl DiffScrollMemory {
    #[must_use]
    pub fn saved(&self, key: &str) -> Option<DiffScrollPosition> {
        self.positions.borrow().get(key).copied()
    }

    pub fn save(&self, key: &str, position: DiffScrollPosition) {
        self.positions.borrow_mut().insert(key.to_owned(), position);
    }
}

/// A saved position, kept within what the diff can scroll to now.
#[must_use]
pub fn clamp_diff_scroll_top(scroll_top: f64, scroll_height: f64, viewport_height: f64) -> f64 {
    if ![scroll_top, scroll_height, viewport_height]
        .iter()
        .all(|number| number.is_finite())
    {
        return 0.0;
    }
    let max_scroll_top = js::max(0.0, scroll_height - viewport_height);
    js::min(js::max(0.0, scroll_top), max_scroll_top)
}

/// Where to scroll: back to the saved position, else to the first change. `change_starts` is the first line of
/// each change on the new side, or `None` while the diff is not ready, and then the answer is `None` too.
#[must_use]
pub fn resolve_diff_scroll_action(
    saved: Option<DiffScrollPosition>,
    change_starts: Option<&[u32]>,
) -> Option<DiffScrollAction> {
    if let Some(position) = saved {
        return Some(DiffScrollAction::Restore { position });
    }
    Some(match change_starts?.first() {
        None => DiffScrollAction::ScrollToTop,
        // A change that only deletes lines at the top starts at line 0.
        Some(start) => DiffScrollAction::RevealLineInCenter {
            line_number: (*start).max(1),
        },
    })
}
