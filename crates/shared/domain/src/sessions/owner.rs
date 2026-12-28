//! Whom a session belongs to: a task, a workflow, a shell pane, a Design agent or a Command Terminal.

use kangentic_shared_types::{ActivityState, SessionStatus, ShellPaneOwner};

use super::{SessionOwner, SessionRow, is_live_session_status};
use crate::activity_engine::is_active;

fn is_set(id: Option<&str>) -> bool {
    id.is_some_and(|id| !id.is_empty())
}

#[must_use]
pub fn is_design_agent_session(session: &impl SessionOwner) -> bool {
    is_set(session.design_agent_for())
}

#[must_use]
pub fn is_working_design_agent(session: &impl SessionRow, activity: Option<ActivityState>) -> bool {
    is_design_agent_session(session)
        && session.status() == SessionStatus::Running
        && is_active(activity)
}

/// Whether the agent ended its turn and is still there.
#[must_use]
pub fn waits_after_its_turn(
    status: Option<SessionStatus>,
    activity: Option<ActivityState>,
) -> bool {
    status == Some(SessionStatus::Running) && activity == Some(ActivityState::Idle)
}

#[must_use]
pub fn is_workflow_agent_session(session: &impl SessionOwner) -> bool {
    is_set(session.workflow_id())
}

#[must_use]
pub fn is_shell_pane_session(session: &impl SessionOwner) -> bool {
    session.shell_for().is_some()
}

/// Whether a session runs beside the agents that share the slots.
#[must_use]
pub fn takes_no_agent_slot(session: &impl SessionOwner) -> bool {
    is_shell_pane_session(session) || is_design_agent_session(session)
}

#[must_use]
pub fn is_command_terminal_session(session: &impl SessionOwner) -> bool {
    session.is_transient() && !is_workflow_agent_session(session) && !takes_no_agent_slot(session)
}

/// The live shell of a shell pane.
#[must_use]
pub fn find_live_shell_pane_session<'a, Row: SessionRow>(
    sessions: &'a [Row],
    project_id: &str,
    owner: &ShellPaneOwner,
) -> Option<&'a Row> {
    sessions.iter().find(|session| {
        session.shell_for() == Some(owner)
            && session.project_id() == project_id
            && is_live_session_status(session.status())
    })
}

/// The live Command Terminal in a slot.
#[must_use]
pub fn find_live_command_terminal_session<'a, Row: SessionRow>(
    sessions: &'a [Row],
    project_id: &str,
    slot: &str,
) -> Option<&'a Row> {
    sessions.iter().find(|session| {
        is_command_terminal_session(*session)
            && session.project_id() == project_id
            && session.command_terminal_slot() == Some(slot)
            && is_live_session_status(session.status())
    })
}
