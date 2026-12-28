//! Whether an agent is at a point where it can be stopped or restarted without losing work.

use indexmap::IndexMap;
use kangentic_activity_tracking::OpenWork;
use kangentic_shared_domain::activity_engine::{is_active, requires_user_interaction};
use kangentic_shared_domain::js;
use kangentic_shared_types::{ActivityState, ActivityStatsSnapshot, SessionStatus};
use serde::Serialize;

/// What an agent that can be stopped is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum QuickSafePoint {
    /// It waits for the user.
    Idle,
    /// It works, and nothing it started would be cut off.
    MidTurn,
}

/// The part of the session manager this asks.
pub trait SafePointReader {
    fn automated_keys_blocker(&self, session_id: &str) -> Option<String>;
    fn open_work(&self, session_id: &str) -> OpenWork;
    fn activity_stats_snapshot(&self, session_id: &str) -> Option<ActivityStatsSnapshot>;
    fn pending_draft(&self, session_id: &str) -> Option<String>;
    /// The session's entry of `getActivityCache()`.
    fn activity(&self, session_id: &str) -> Option<ActivityState>;
}

/// `None` when stopping the agent now would lose something: a question on its screen, a command or an agent
/// it started, or what the user has typed.
pub fn quick_safe_point(
    sessions: &dyn SafePointReader,
    session_id: &str,
) -> Option<QuickSafePoint> {
    if sessions.automated_keys_blocker(session_id).is_some() {
        return None;
    }
    let open_work = sessions.open_work(session_id);
    if !open_work.background_shells.is_empty() || !open_work.background_subagents.is_empty() {
        return None;
    }
    let has_subagents = sessions
        .activity_stats_snapshot(session_id)
        .is_some_and(|stats| stats.subagent_depth.get() > 0.0);
    if has_subagents {
        return None;
    }
    let draft = sessions.pending_draft(session_id).unwrap_or_default();
    if !js::trim(&draft).is_empty() {
        return None;
    }
    if requires_user_interaction(sessions.activity(session_id)) {
        Some(QuickSafePoint::Idle)
    } else {
        Some(QuickSafePoint::MidTurn)
    }
}

/// Whether any of the sessions, each with its id, runs an agent that works. `activity` is what
/// `SessionManager::activity_cache` gives, which leaves hidden agents out.
pub fn any_agent_working<'a>(
    sessions: impl IntoIterator<Item = (&'a str, SessionStatus)>,
    activity: &IndexMap<String, ActivityState>,
) -> bool {
    sessions.into_iter().any(|(id, status)| {
        status == SessionStatus::Running && is_active(activity.get(id).copied())
    })
}
