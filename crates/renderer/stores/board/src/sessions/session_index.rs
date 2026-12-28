//! Which session stands for a task, and taking sessions in and out of the state.

use std::collections::HashSet;

use indexmap::IndexMap;
use kangentic_shared_domain::sessions::{SessionOwner, SessionRow, prefer_session_for_task};
use kangentic_shared_types::{Session, SessionStatus, ShellPaneOwner};

use super::state::SessionState;
use crate::{ById, Shared};

impl SessionOwner for Shared<Session> {
    fn is_transient(&self) -> bool {
        Session::is_transient(self)
    }

    fn workflow_id(&self) -> Option<&str> {
        SessionOwner::workflow_id(&**self)
    }

    fn shell_for(&self) -> Option<&ShellPaneOwner> {
        SessionOwner::shell_for(&**self)
    }

    fn design_agent_for(&self) -> Option<&str> {
        SessionOwner::design_agent_for(&**self)
    }
}

impl SessionRow for Shared<Session> {
    fn id(&self) -> &str {
        &self.id
    }

    fn task_id(&self) -> &str {
        &self.task_id
    }

    fn project_id(&self) -> &str {
        &self.project_id
    }

    fn status(&self) -> SessionStatus {
        self.status
    }

    fn started_at(&self) -> &str {
        &self.started_at
    }

    fn command_terminal_slot(&self) -> Option<&str> {
        SessionRow::command_terminal_slot(&**self)
    }
}

/// The session that stands for a task: the live one, or else the newest.
#[must_use]
pub fn find_session_for_task<'a, Row: SessionRow>(
    sessions: &'a [Row],
    task_id: &str,
) -> Option<&'a Row> {
    sessions
        .iter()
        .filter(|session| session.task_id() == task_id)
        .reduce(|best, session| prefer_session_for_task(best, session))
}

/// The session that stands for each task, in the order the tasks first come up.
#[must_use]
pub fn build_session_by_task_id(sessions: &[Shared<Session>]) -> ById<Shared<Session>> {
    let mut by_task: IndexMap<String, Shared<Session>> = IndexMap::new();
    for session in sessions {
        let preferred = by_task
            .get(&session.task_id)
            .map_or(session, |current| prefer_session_for_task(current, session))
            .clone();
        by_task.insert(session.task_id.clone(), preferred);
    }
    Shared::new(by_task)
}

/// Whether the state holds anything of a session.
#[must_use]
pub fn has_session_state(state: &SessionState, session_id: &str) -> bool {
    state
        .sessions
        .iter()
        .any(|session| session.id == session_id)
        || state.active_session_id.as_deref() == Some(session_id)
        || state.session_usage.contains_key(session_id)
        || state.session_first_output.contains_key(session_id)
        || state.session_activity.contains_key(session_id)
        || state.session_activity_reason.contains_key(session_id)
        || state.session_events.contains_key(session_id)
        || state.session_message_trails.contains_key(session_id)
}

/// Puts a list of sessions in the state, with the index that goes with it.
pub fn set_sessions(state: &mut SessionState, sessions: Vec<Shared<Session>>) {
    state.session_by_task_id = build_session_by_task_id(&sessions);
    state.sessions = Shared::new(sessions);
}

/// Adds a session, or takes the place of the one with its id. Every other session of its task goes.
pub fn upsert_session(state: &mut SessionState, next: &Shared<Session>) {
    let in_place = state.sessions.iter().any(|session| session.id == next.id);
    let mut sessions: Vec<Shared<Session>> = state
        .sessions
        .iter()
        .filter(|session| (in_place && session.id == next.id) || session.task_id != next.task_id)
        .map(|session| if session.id == next.id { next } else { session }.clone())
        .collect();
    if !in_place {
        sessions.push(next.clone());
    }
    set_sessions(state, sessions);
}

/// Takes out every session of the tasks `leaves` answers yes for.
pub fn remove_sessions_of_tasks(state: &mut SessionState, leaves: impl Fn(&str) -> bool) {
    let remaining = state
        .sessions
        .iter()
        .filter(|session| !leaves(&session.task_id))
        .cloned()
        .collect();
    set_sessions(state, remaining);
}

/// Takes out sessions with everything the state holds for them.
pub fn remove_sessions(state: &mut SessionState, session_ids: &[String]) {
    fn omit<T: Clone>(record: &mut ById<T>, ids: &HashSet<&str>) {
        record.change(|record| record.retain(|id, _| !ids.contains(id.as_str())));
    }

    let ids: HashSet<&str> = session_ids.iter().map(String::as_str).collect();
    let remaining = state
        .sessions
        .iter()
        .filter(|session| !ids.contains(session.id.as_str()))
        .cloned()
        .collect();
    set_sessions(state, remaining);
    if state
        .active_session_id
        .as_deref()
        .is_some_and(|active| ids.contains(active))
    {
        state.active_session_id = None;
    }
    omit(&mut state.session_usage, &ids);
    omit(&mut state.session_first_output, &ids);
    omit(&mut state.session_activity, &ids);
    omit(&mut state.session_activity_reason, &ids);
    omit(&mut state.session_events, &ids);
    omit(&mut state.session_message_trails, &ids);
}
