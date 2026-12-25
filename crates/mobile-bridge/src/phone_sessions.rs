//! The sessions, as the phone link sees them.

use kangentic_shared_types::{ActivityReason, ActivityState, Session};

/// What the phone link asks of the session manager.
pub trait PhoneSessions {
    /// A session the app holds, one that ended included until it is removed.
    fn session(&self, session_id: &str) -> Option<Session>;

    fn list(&self) -> Vec<Session>;

    fn activity(&self, session_id: &str) -> Option<ActivityState>;

    fn activity_reason(&self, session_id: &str) -> Option<ActivityReason>;
}
