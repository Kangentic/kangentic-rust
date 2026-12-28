//! A task's Design agent: a second session that works for the task, beside the task's own.

use kangentic_shared_domain::activity_engine::is_active;
use kangentic_shared_domain::sessions::{
    SessionOwner, is_live_session_status, is_working_design_agent, waits_after_its_turn,
};
use kangentic_shared_types::{ActivityReason, ActivityState, Session, SessionStatus};
use serde::Serialize;

use super::session_index::find_session_for_task;
use super::state::SessionState;
use crate::Shared;

/// The Design agent of a task, while it runs or waits to.
#[must_use]
pub fn select_design_agent_session<'a>(
    sessions: &'a [Shared<Session>],
    project_id: &str,
    task_id: &str,
) -> Option<&'a Shared<Session>> {
    sessions.iter().find(|session| {
        session.design_agent_for() == Some(task_id)
            && session.project_id == project_id
            && is_live_session_status(session.status)
    })
}

/// The id of a task's Design agent while it draws.
///
/// The last one in the list wins, as in the original. It keeps an index of them for each list of sessions,
/// which saves nothing here: the list is short.
#[must_use]
pub fn working_design_agent_id<'a>(state: &'a SessionState, task_id: &str) -> Option<&'a str> {
    let design_agent = state.sessions.iter().rev().find(|session| {
        !task_id.is_empty()
            && session.design_agent_for() == Some(task_id)
            && session.status == SessionStatus::Running
    })?;
    let activity = state.session_activity.get(&design_agent.id).copied();
    is_working_design_agent(design_agent, activity).then_some(design_agent.id.as_str())
}

/// The session whose activity a task shows: its own, or its Design agent's while only that one works.
#[must_use]
pub fn shown_activity_session_id<'a>(
    state: &'a SessionState,
    task_id: &str,
    session_id: Option<&'a str>,
) -> Option<&'a str> {
    let own = session_id
        .filter(|id| !id.is_empty())
        .and_then(|id| state.session_activity.get(id))
        .copied();
    if own == Some(ActivityState::Permission) || is_active(own) {
        return session_id;
    }
    working_design_agent_id(state, task_id).or(session_id)
}

/// What a toast about an agent that stopped is about.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct IdleToastSubject {
    pub session: Shared<Session>,
    pub state: ActivityState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<Shared<ActivityReason>>,
}

/// Whom to name when `session_id` goes to `activity`, or `None` for no toast: a task whose Design agent
/// still draws is not idle, and a Design agent that is done hands over to the task it works for.
#[must_use]
pub fn idle_toast_subject(
    state: &SessionState,
    session_id: &str,
    activity: ActivityState,
    reason: Option<Shared<ActivityReason>>,
) -> Option<IdleToastSubject> {
    let session = state
        .sessions
        .iter()
        .find(|session| session.id == session_id)?;
    let Some(task_id) = session.design_agent_for().filter(|id| !id.is_empty()) else {
        let held = activity == ActivityState::Idle
            && working_design_agent_id(state, &session.task_id).is_some();
        return (!held).then(|| IdleToastSubject {
            session: session.clone(),
            state: activity,
            reason,
        });
    };
    if is_active(Some(activity)) || working_design_agent_id(state, task_id).is_some() {
        return None;
    }
    let own = find_session_for_task(&state.sessions, task_id)?;
    let own_activity = state.session_activity.get(&own.id).copied()?;
    waits_after_its_turn(Some(own.status), Some(own_activity)).then(|| IdleToastSubject {
        session: own.clone(),
        state: own_activity,
        reason: state.session_activity_reason.get(&own.id).cloned(),
    })
}
