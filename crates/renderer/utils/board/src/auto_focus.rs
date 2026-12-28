//! Which tab the bottom panel turns to when a session starts or stops waiting for the user.

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_domain::activity_engine::requires_user_interaction;
use kangentic_shared_types::{ACTIVITY_TAB, ActivityState, Session, SessionStatus};

/// A session's change, and what the panel shows when it comes.
#[derive(Debug, Clone, Copy)]
pub struct AutoFocusInput<'a> {
    pub session_id: &'a str,
    pub new_state: ActivityState,
    pub previous_state: Option<ActivityState>,
    pub current_active_session_id: Option<&'a str>,
    /// Sessions a task window shows.
    pub owned_session_ids: &'a IndexSet<String>,
    pub session_activity: &'a IndexMap<String, ActivityState>,
    pub sessions: &'a [Session],
}

/// The session to turn to. `None` leaves the panel as it is.
#[must_use]
pub fn resolve_auto_focus_target<'a>(input: &AutoFocusInput<'a>) -> Option<&'a str> {
    let session_id = input.session_id;
    if input.current_active_session_id == Some(ACTIVITY_TAB)
        || input.previous_state == Some(input.new_state)
        || input.owned_session_ids.contains(session_id)
    {
        return None;
    }
    // A session with no state yet counts as waiting.
    let is_paused = |session: &&Session| {
        let activity = input.session_activity.get(&session.id).copied();
        session.status == SessionStatus::Running
            && !input.owned_session_ids.contains(&session.id)
            && requires_user_interaction(Some(activity.unwrap_or(ActivityState::Idle)))
    };
    let is_active =
        |session: &&Session| Some(session.id.as_str()) == input.current_active_session_id;
    if requires_user_interaction(Some(input.new_state)) {
        let is_viewing_paused = input
            .sessions
            .iter()
            .any(|session| is_active(&session) && is_paused(&session));
        return (!is_viewing_paused).then_some(session_id);
    }
    if input.current_active_session_id != Some(session_id) {
        return None;
    }
    let mut others = input
        .sessions
        .iter()
        .filter(|session| session.id != session_id);
    others.find(is_paused).map(|session| session.id.as_str())
}
