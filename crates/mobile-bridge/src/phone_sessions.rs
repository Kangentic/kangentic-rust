//! The sessions, as the phone link sees them.

use kangentic_shared_types::Session;

/// What the phone link asks of the session manager.
pub trait PhoneSessions {
    /// A session the app holds, one that ended included until it is removed.
    fn session(&self, session_id: &str) -> Option<Session>;
}
