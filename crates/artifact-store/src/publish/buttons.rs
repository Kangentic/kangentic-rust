//! Which Publish buttons each window shows. A Publish that ends while its button is on a screen needs no toast, and
//! the button can be in another window than the one that toasts.

use std::collections::HashSet;
use std::sync::Mutex;

use indexmap::IndexMap;

use crate::lock;

/// The buttons of every window, by `projectId:taskId:artifactId:version`.
#[derive(Default)]
pub struct PublishButtonsShown {
    by_window: Mutex<IndexMap<u32, HashSet<String>>>,
}

impl PublishButtonsShown {
    /// Replaces what a window shows. A window names all of it each time, so the next report mends a lost one.
    pub fn sync(&self, window_id: u32, keys: Vec<String>) {
        let mut by_window = lock(&self.by_window);
        if keys.is_empty() {
            by_window.shift_remove(&window_id);
        } else {
            by_window.insert(window_id, keys.into_iter().collect());
        }
    }

    #[must_use]
    pub fn windows_showing(&self, key: &str) -> Vec<u32> {
        let by_window = lock(&self.by_window);
        let showing = by_window.iter().filter(|(_, keys)| keys.contains(key));
        showing.map(|(window_id, _)| *window_id).collect()
    }
}
