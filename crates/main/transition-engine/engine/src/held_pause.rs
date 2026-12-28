//! A pause that lasts until someone resumes the task, against one the app ends by itself.

use kangentic_shared_types::{OrUnknown, SessionRecord, SessionRecordStatus, SuspendedBy};

pub use kangentic_db_repositories::HELD_PAUSE_SOURCES;

/// Whether a pause from this source holds.
#[must_use]
pub fn is_held_pause_source(suspended_by: Option<&OrUnknown<SuspendedBy>>) -> bool {
    suspended_by
        .and_then(OrUnknown::known)
        .is_some_and(|source| HELD_PAUSE_SOURCES.contains(&source))
}

/// Whether a session is paused, and stays so.
#[must_use]
pub fn is_held_pause(record: Option<&SessionRecord>) -> bool {
    record.is_some_and(|record| {
        record.status == SessionRecordStatus::Suspended
            && is_held_pause_source(record.suspended_by.as_ref())
    })
}
