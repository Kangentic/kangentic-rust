//! The pages that show the live link of an artifact. The app answers them in its own way, so it has to know them.

use std::collections::HashSet;
use std::sync::Mutex;

use kangentic_browser_sessions::registry::guest_stores::GuestId;

use crate::lock;

/// The app makes one and shares it.
#[derive(Debug, Default)]
pub struct LiveLinkGuests(Mutex<HashSet<GuestId>>);

impl LiveLinkGuests {
    pub fn mark(&self, guest: GuestId) {
        lock(&self.0).insert(guest);
    }

    #[must_use]
    pub fn contains(&self, guest: GuestId) -> bool {
        lock(&self.0).contains(&guest)
    }

    /// Its number may be given to another page.
    pub fn forget(&self, guest: GuestId) {
        lock(&self.0).remove(&guest);
    }
}
