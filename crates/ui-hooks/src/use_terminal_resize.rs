//! The bottom panel's terminal.

use indexmap::IndexSet;
use kangentic_shared_types::Session;
use kangentic_ui_helpers_board::focused_sessions::{PanelSessionInput, derive_panel_session_id};
use kangentic_ui_helpers_text::panel_sessions::{PanelSessionsInput, derive_panel_sessions};
use kangentic_ui_stores::sessions::SessionState;

/// The sessions as plain rows, for the functions that know no store.
pub(crate) fn plain_sessions(state: &SessionState) -> Vec<Session> {
    state
        .sessions
        .iter()
        .map(|session| Session::clone(session))
        .collect()
}

/// The session whose terminal the bottom panel shows, when it has a terminal in the page at all.
pub(crate) fn panel_session_id(
    state: &SessionState,
    project_id: Option<&str>,
    panel_shows_terminal: bool,
) -> Option<String> {
    if !panel_shows_terminal {
        return None;
    }
    let sessions = plain_sessions(state);
    let panel = derive_panel_sessions(&PanelSessionsInput {
        sessions: &sessions,
        current_project_id: project_id,
        dialog_session_ids: &state.dialog_session_ids,
        remote_detail_task_ids: &state.remote_detail_task_ids,
        mobile_terminal_streamed_session_ids: &state.mobile_terminal_streamed_session_ids,
    });
    let owned: IndexSet<String> = panel.owned.into_iter().map(str::to_owned).collect();
    derive_panel_session_id(&PanelSessionInput {
        active_session_id: state.active_session_id.as_deref(),
        sessions: &sessions,
        current_project_id: project_id,
        session_activity: &state.session_activity,
        owned_session_ids: Some(&owned),
        panel_shows_terminal,
    })
    .map(str::to_owned)
}

/// The session whose terminal the bottom panel shows once it is open.
#[must_use]
pub fn panel_arrival_session_id(state: &SessionState, project_id: Option<&str>) -> Option<String> {
    panel_session_id(state, project_id, true)
}
