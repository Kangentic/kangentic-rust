//! `sessionManager`, as far as the tools that steer another agent ask it.

use std::sync::Arc;

use kangentic_shared_types::{ActivityState, ActivityStatsSnapshotRecentTransition};
use tokio::sync::broadcast;

use crate::request::caller_task::CallerSessions;

/// An `activity`, `exit` or `session-removed` event of a session.
#[derive(Debug, Clone)]
pub struct SessionChange {
    pub session_id: Arc<str>,
    /// The state an `activity` event tells of. It may be over before anybody reads this.
    pub activity: Option<ActivityState>,
}

/// The sessions that run now, and what their agents do.
pub trait AgentSessions: CallerSessions {
    /// `isWritable`: the terminal takes input.
    fn is_writable(&self, session_id: &str) -> bool;

    /// `getActivityCache()[sessionId]`
    fn activity(&self, session_id: &str) -> Option<ActivityState>;

    /// `automatedKeysBlocker`: why nothing may be typed into the session for somebody else now.
    fn automated_keys_blocker(&self, session_id: &str) -> Option<String>;

    /// `findLiveSessionByTaskId`
    fn live_session_of_task(&self, task_id: &str) -> Option<String>;

    /// `getSessionProjectId`
    fn project_of(&self, session_id: &str) -> Option<String>;

    /// `getActivityStatsSnapshot(sessionId).recentTransitions`, oldest first.
    fn recent_transitions(&self, session_id: &str) -> Vec<ActivityStatsSnapshotRecentTransition>;

    /// Every event of a session, from now on.
    ///
    /// Whoever sends these tells [`SessionSends`](crate::tools::session_send::SessionSends) of the event first. A
    /// message that waited for the turn to end is then already on its way when a wait for that turn looks.
    fn changes(&self) -> broadcast::Receiver<SessionChange>;
}
