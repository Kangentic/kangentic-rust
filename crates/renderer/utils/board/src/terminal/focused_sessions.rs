//! Which sessions' terminals are on the screen, and which one the bottom panel shows.

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_domain::activity_engine::requires_user_interaction;
use kangentic_shared_types::{ACTIVITY_TAB, ActivityState, Session, SessionStatus};

/// What is on the screen now.
#[derive(Debug, Clone, Copy, Default)]
pub struct FocusedSessionsInput<'a> {
    /// Whether the window shows the board, and not the backlog or another page.
    pub is_board_view: bool,
    /// The setting. The panel is hidden only when it is off, so `None` shows it.
    pub terminal_panel_visible: Option<bool>,
    pub panel_session_id: Option<&'a str>,
    /// The sessions in task windows.
    pub dialog_session_ids: &'a [String],
    pub command_bar_visible: bool,
    pub transient_session_ids: &'a [String],
    /// Sessions in a window that is mounted but hidden.
    pub parked_session_ids: Option<&'a IndexSet<String>>,
    /// Sessions another window shows.
    pub remotely_owned_session_ids: Option<&'a IndexSet<String>>,
    pub workflow_agent_session_id: Option<&'a str>,
    pub shell_pane_session_ids: &'a [String],
}

/// The sessions to stream output for, each one once.
#[must_use]
pub fn derive_focused_session_ids(input: &FocusedSessionsInput<'_>) -> IndexSet<String> {
    let has = |ids: Option<&IndexSet<String>>, id: &str| ids.is_some_and(|ids| ids.contains(id));
    let in_view = |ids: &[String]| {
        let mut ids = ids.to_vec();
        ids.retain(|id| !has(input.parked_session_ids, id));
        ids
    };
    let mut focused: IndexSet<String> = in_view(input.dialog_session_ids).into_iter().collect();
    let panel_shows = input.is_board_view && input.terminal_panel_visible != Some(false);
    let panel_session_id = input
        .panel_session_id
        .filter(|id| panel_shows && !id.is_empty() && !has(input.remotely_owned_session_ids, id));
    focused.extend(panel_session_id.map(str::to_owned));
    if input.command_bar_visible {
        focused.extend(in_view(input.transient_session_ids));
    }
    let workflow_agent = input.workflow_agent_session_id.filter(|id| !id.is_empty());
    focused.extend(workflow_agent.map(str::to_owned));
    focused.extend(in_view(input.shell_pane_session_ids));
    focused
}

/// What the bottom panel chooses from.
#[derive(Debug, Clone, Copy)]
pub struct PanelSessionInput<'a> {
    /// The tab the user chose, which can be [`ACTIVITY_TAB`].
    pub active_session_id: Option<&'a str>,
    pub sessions: &'a [Session],
    pub current_project_id: Option<&'a str>,
    pub session_activity: &'a IndexMap<String, ActivityState>,
    /// Sessions a task window shows.
    pub owned_session_ids: Option<&'a IndexSet<String>>,
    /// The tasks of the project's other boards, which have no tab either.
    pub other_board_task_ids: Option<&'a IndexSet<String>>,
    pub panel_shows_terminal: bool,
}

/// The session the bottom panel shows: the chosen tab, or else the first that waits for the user, or else the
/// first that runs.
#[must_use]
pub fn derive_panel_session_id<'a>(input: &PanelSessionInput<'a>) -> Option<&'a str> {
    if !input.panel_shows_terminal || input.active_session_id == Some(ACTIVITY_TAB) {
        return None;
    }
    let is_owned = |id: &str| {
        input
            .owned_session_ids
            .is_some_and(|owned| owned.contains(id))
    };
    let is_on_other_board = |task_id: &str| {
        input
            .other_board_task_ids
            .is_some_and(|task_ids| task_ids.contains(task_id))
    };
    let running: Vec<&str> = input
        .sessions
        .iter()
        .filter(|session| {
            session.status == SessionStatus::Running
                && Some(session.project_id.as_str()) == input.current_project_id
                && session.transient != Some(true)
                && !is_owned(&session.id)
                && !is_on_other_board(&session.task_id)
        })
        .map(|session| session.id.as_str())
        .collect();
    let find = |wanted: &dyn Fn(&str) -> bool| running.iter().copied().find(|id| wanted(id));
    find(&|id| Some(id) == input.active_session_id)
        .or_else(|| find(&|id| requires_user_interaction(input.session_activity.get(id).copied())))
        .or_else(|| running.first().copied())
}
