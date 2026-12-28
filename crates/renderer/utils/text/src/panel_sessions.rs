//! Which sessions the bottom panel shows. A terminal is in one place at a time, so one that a task window or a
//! phone shows is not in the panel.

use indexmap::IndexSet;
use kangentic_shared_types::{Session, SessionStatus};
use serde::Serialize;

#[derive(Debug, Clone, Copy)]
pub struct PanelSessionsInput<'a> {
    pub sessions: &'a [Session],
    pub current_project_id: Option<&'a str>,
    /// The sessions that this window's task windows show.
    pub dialog_session_ids: &'a [String],
    /// The tasks that other windows show.
    pub remote_detail_task_ids: &'a [String],
    /// The sessions a paired phone shows.
    pub mobile_terminal_streamed_session_ids: &'a [String],
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PanelSessions<'a> {
    /// The project's running sessions.
    pub active: Vec<&'a Session>,
    /// The ids of the sessions shown elsewhere, of any project.
    pub owned: IndexSet<&'a str>,
    /// The active ones that the panel shows.
    pub visible: Vec<&'a Session>,
}

#[must_use]
pub fn derive_panel_sessions<'a>(input: &PanelSessionsInput<'a>) -> PanelSessions<'a> {
    let is_active = |session: &&Session| {
        session.status == SessionStatus::Running
            && Some(session.project_id.as_str()) == input.current_project_id
            && session.transient != Some(true)
    };
    let active: Vec<&Session> = input.sessions.iter().filter(is_active).collect();
    let is_shown_remotely =
        |session: &&Session| input.remote_detail_task_ids.contains(&session.task_id);
    let remote = input.sessions.iter().filter(is_shown_remotely);
    let streamed = input.mobile_terminal_streamed_session_ids.iter();
    let owned: IndexSet<&str> = (input.dialog_session_ids.iter())
        .chain(remote.map(|session| &session.id))
        .chain(streamed)
        .map(String::as_str)
        .collect();
    let is_visible = |session: &&Session| !owned.contains(session.id.as_str());
    let visible = active.iter().copied().filter(is_visible).collect();
    PanelSessions {
        active,
        owned,
        visible,
    }
}
