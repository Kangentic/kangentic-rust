//! What the app remembers about each page beside the pane's own record: who slowed it down, what size an
//! agent gave it, and why it stopped.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use serde::Serialize;

use crate::registry::guests::Guest;
use crate::sync::{guarded, lock};

/// The app's number for one page, which it never uses again.
pub type GuestId = u32;

/// Which agent session slowed each page down. Kept from the moment it was set, because a pane's session id
/// changes in place when a conversation restarts, and the session that ends is the one to undo.
#[derive(Debug, Default)]
pub struct ThrottleOwners {
    by_guest: Mutex<BTreeMap<GuestId, Option<String>>>,
}

impl ThrottleOwners {
    pub fn remember(&self, guest: GuestId, session_id: Option<&str>) {
        lock(&self.by_guest).insert(guest, session_id.map(str::to_owned));
    }

    /// Whether there was one.
    pub fn forget(&self, guest: GuestId) -> bool {
        lock(&self.by_guest).remove(&guest).is_some()
    }

    #[must_use]
    pub fn guests_of_session(&self, session_id: &str) -> Vec<GuestId> {
        lock(&self.by_guest)
            .iter()
            .filter(|(_, owner)| owner.as_deref() == Some(session_id))
            .map(|(guest, _)| *guest)
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ViewportMechanism {
    DeviceEmulation,
    WindowResize,
    LaneResize,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ViewportSize {
    pub width: f64,
    pub height: f64,
}

/// The size an agent gave a page.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewportOverride {
    /// The session that asked, as it was then.
    pub session_id: Option<String>,
    pub mechanism: ViewportMechanism,
    pub requested: ViewportSize,
    pub measured: ViewportSize,
    pub device_scale_factor: f64,
    /// The zoom before the first size was set, for a reset to put back.
    pub zoom_before: f64,
    pub applied_at: String,
}

/// Tells the windows about a page's size. `None` means it has its own size again.
pub type ViewportOverrideSender = Arc<dyn Fn(GuestId, Option<&ViewportOverride>) + Send + Sync>;

#[derive(Default)]
pub struct ViewportOverrides {
    by_guest: Mutex<BTreeMap<GuestId, ViewportOverride>>,
    sender: Mutex<Option<ViewportOverrideSender>>,
}

impl ViewportOverrides {
    pub fn set_sender(&self, sender: Option<ViewportOverrideSender>) {
        *lock(&self.sender) = sender;
    }

    pub fn push(&self, guest: GuestId, value: Option<&ViewportOverride>) {
        let sender = lock(&self.sender).clone();
        if let Some(send) = sender {
            send(guest, value);
        }
    }

    #[must_use]
    pub fn get(&self, guest: GuestId) -> Option<ViewportOverride> {
        lock(&self.by_guest).get(&guest).cloned()
    }

    pub fn remember(&self, guest: GuestId, value: ViewportOverride) {
        lock(&self.by_guest).insert(guest, value);
    }

    /// Whether there was one. The page itself keeps its size: this is for a page that is going away.
    pub fn forget(&self, guest: GuestId) -> bool {
        lock(&self.by_guest).remove(&guest).is_some()
    }

    #[must_use]
    pub fn guests_of_session(&self, session_id: &str) -> Vec<GuestId> {
        lock(&self.by_guest)
            .iter()
            .filter(|(_, value)| value.session_id.as_deref() == Some(session_id))
            .map(|(guest, _)| *guest)
            .collect()
    }
}

/// Called after each change of which pages are stopped.
pub type CrashListener = Arc<dyn Fn() + Send + Sync>;

/// Why each stopped page stopped.
#[derive(Default)]
pub struct GuestCrashes {
    reasons: Mutex<HashMap<GuestId, String>>,
    listener: Mutex<Option<CrashListener>>,
}

impl GuestCrashes {
    pub fn set_listener(&self, listener: Option<CrashListener>) {
        *lock(&self.listener) = listener;
    }

    fn announce(&self) {
        let listener = lock(&self.listener).clone();
        if let Some(announce) = listener {
            guarded("[browser-crash] crash-change listener", || announce());
        }
    }

    /// Listens to a page for as long as it is there.
    pub fn track(self: &Arc<Self>, guest: &Guest) {
        let id = guest.id;
        let crashes = Arc::clone(self);
        guest.keep(
            guest
                .page
                .on_crash(Box::new(move |reason| crashes.note_stopped(id, reason))),
        );
        let crashes = Arc::clone(self);
        guest.keep(
            guest
                .page
                .on_dom_ready(Box::new(move || crashes.note_cleared(id))),
        );
        let crashes = Arc::clone(self);
        guest.keep(
            guest
                .page
                .on_gone(Box::new(move || crashes.note_cleared(id))),
        );
    }

    /// The page's process went away. `reason` is Electron's word for it: `crashed`, `oom`, `killed` and so on.
    pub fn note_stopped(&self, guest: GuestId, reason: &str) {
        lock(&self.reasons).insert(guest, reason.to_owned());
        self.announce();
    }

    /// The page loaded again, or is gone for good.
    pub fn note_cleared(&self, guest: GuestId) {
        let had_one = lock(&self.reasons).remove(&guest).is_some();
        if had_one {
            self.announce();
        }
    }

    #[must_use]
    pub fn reason(&self, guest: GuestId) -> Option<String> {
        lock(&self.reasons).get(&guest).cloned()
    }
}
