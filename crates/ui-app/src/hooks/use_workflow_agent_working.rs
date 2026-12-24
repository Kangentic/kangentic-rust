//! Whether the agent of a workflow works now.

use kangentic_shared_domain::activity_engine::is_active;
use kangentic_shared_types::{Session, SessionStatus};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores_board::Shared;

use crate::frame::use_frame;

/// The session of a workflow's agent: the first that has not exited, or else the last that has.
#[must_use]
pub fn select_agent_session<'a>(
    sessions: &'a [Shared<Session>],
    workflow_id: &str,
) -> Option<&'a Shared<Session>> {
    let of_workflow = || {
        let is_its = |session: &&Shared<Session>| {
            session.workflow_id.as_ref().and_then(Option::as_deref) == Some(workflow_id)
        };
        sessions.iter().filter(is_its)
    };
    of_workflow()
        .find(|session| session.status != SessionStatus::Exited)
        .or_else(|| of_workflow().next_back())
}

#[must_use]
pub fn use_workflow_agent_working(workflow_id: Option<&str>) -> bool {
    let workflow_id = workflow_id.filter(|id| !id.is_empty()).map(str::to_owned);
    use_store(&use_frame().sessions, move |state| {
        let Some(workflow_id) = &workflow_id else {
            return false;
        };
        select_agent_session(&state.sessions, workflow_id).is_some_and(|session| {
            session.status == SessionStatus::Running
                && is_active(state.session_activity.get(&session.id).copied())
        })
    })
}
