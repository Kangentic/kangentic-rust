//! The announcements page: `announcements-store.ts`.

use jiff::Timestamp;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
pub use kangentic_shared_domain::release::count_unread_announcements as select_unread_announcement_count;
use kangentic_shared_domain::release::mark_archive_entry_read;
use kangentic_shared_types::AnnouncementArchiveEntry;

use crate::handle::{handle, state};
use crate::window::{Answer, Window};
use crate::{Running, Shared};

/// What the announcements need besides [`Window`].
pub trait AnnouncementsWindow: Window {
    /// `announcements.getHistory`
    fn announcement_history(&self) -> Answer<Vec<AnnouncementArchiveEntry>>;
    /// `announcements.markRead`
    fn mark_announcement_read(&self, announcement_id: &str) -> Answer<()>;
}

state! {
    /// What was announced, the newest first, and the page that lists it.
    AnnouncementsState,
    /// The parts of [`AnnouncementsState`].
    AnnouncementsField {
        history: Shared<Vec<AnnouncementArchiveEntry>> = History "history",
        page_open: bool = PageOpen "pageOpen",
        /// The earlier announcement that shows its whole text.
        expanded_id: Option<String> = ExpandedId "expandedId",
    }
}

impl AnnouncementsState {
    /// Takes a new list. The newest one always shows its whole text, so it is not the expanded one.
    pub fn receive_history(&mut self, history: Vec<AnnouncementArchiveEntry>) {
        if self.expanded_id.as_ref() == history.first().map(|entry| &entry.announcement.id) {
            self.expanded_id = None;
        }
        self.history = history.into();
    }

    pub fn open_page(&mut self) {
        self.page_open = true;
    }

    pub fn close_page(&mut self) {
        self.page_open = false;
        self.expanded_id = None;
    }

    pub fn toggle_page(&mut self) {
        if self.page_open {
            self.close_page();
        } else {
            self.open_page();
        }
    }
}

handle! {
    /// The announcements of a window, and what can be done with them.
    Announcements: AnnouncementsState, AnnouncementsField, AnnouncementsWindow, ()
}

impl Announcements {
    pub fn load_history(&self) -> Running<Result<(), CaughtError>> {
        let this = self.clone();
        self.start(async move {
            let history = this.window().announcement_history().await?;
            this.set(|state| state.receive_history(history));
            Ok(())
        })
    }

    /// Shows or hides the whole text of an earlier announcement. Showing it marks it as read.
    pub fn toggle_expanded(&self, announcement_id: &str) {
        if self.get().expanded_id.as_deref() == Some(announcement_id) {
            self.set(|state| state.expanded_id = None);
            return;
        }
        self.mark_read(announcement_id);
        self.set(|state| state.expanded_id = Some(announcement_id.to_owned()));
    }

    /// Marks it here at once, and tells the main process, whose answer nobody waits for.
    pub fn mark_read(&self, announcement_id: &str) {
        let now = Timestamp::from_millisecond(self.window().now()).unwrap_or_default();
        let mut stamped = self.get().history.to_vec();
        if mark_archive_entry_read(&mut stamped, announcement_id, now) {
            self.set(|state| state.history = stamped.into());
        }
        drop(self.window().mark_announcement_read(announcement_id));
    }
}
