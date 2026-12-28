//! What a task's card and window show of its session: starting, running, paused or ended.

use indexmap::IndexMap;
use kangentic_i18n::t;
use kangentic_shared_domain::sessions::SessionLifecyclePhase;
use kangentic_shared_types::{
    ActivityState, Number, Session, SessionDisplayState, SessionStatus, SessionUsage, Swimlane,
    SwimlaneRole, Task,
};
use serde::{Deserialize, Serialize};

/// The kinds of [`SessionDisplayState`], without what each one holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SessionDisplayKind {
    None,
    Preparing,
    Initializing,
    Queued,
    Running,
    Suspended,
    Exited,
}

impl From<&SessionDisplayState> for SessionDisplayKind {
    fn from(state: &SessionDisplayState) -> Self {
        match state {
            SessionDisplayState::None => Self::None,
            SessionDisplayState::Preparing { .. } => Self::Preparing,
            SessionDisplayState::Initializing { .. } => Self::Initializing,
            SessionDisplayState::Queued => Self::Queued,
            SessionDisplayState::Running { .. } => Self::Running,
            SessionDisplayState::Suspended { .. } => Self::Suspended,
            SessionDisplayState::Exited { .. } => Self::Exited,
        }
    }
}

/// What the body of a task's window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TaskDetailSurface {
    Terminal,
    LaunchOverlay,
    QueuedPlaceholder,
    ResumePrompt,
    /// Nothing of a session.
    Inert,
}

/// Whether a task in such a column can have a session. Only To Do has none. A column with no role, or with one
/// this version does not know, has.
#[must_use]
pub fn lane_holds_session(lane_role: Option<SwimlaneRole>) -> bool {
    match lane_role {
        Some(SwimlaneRole::Todo) => false,
        Some(SwimlaneRole::Done) | None => true,
    }
}

/// What a task's window shows. A session that is live shows even in To Do, because the board can be behind the
/// main process.
#[must_use]
pub fn task_detail_surface_for(
    kind: SessionDisplayKind,
    lane_role: Option<SwimlaneRole>,
) -> TaskDetailSurface {
    use SessionDisplayKind as Kind;
    let shows_paused = lane_holds_session(lane_role);
    match kind {
        Kind::Running | Kind::Initializing => TaskDetailSurface::Terminal,
        Kind::Queued => TaskDetailSurface::QueuedPlaceholder,
        Kind::Exited if shows_paused => TaskDetailSurface::Terminal,
        Kind::Preparing if shows_paused => TaskDetailSurface::LaunchOverlay,
        Kind::Suspended if shows_paused => TaskDetailSurface::ResumePrompt,
        Kind::Exited | Kind::Preparing | Kind::Suspended | Kind::None => TaskDetailSurface::Inert,
    }
}

/// Whether a task's window opens on its form.
#[must_use]
pub fn opens_on_edit_form(
    kind: SessionDisplayKind,
    lane_role: Option<SwimlaneRole>,
    is_archived: bool,
) -> bool {
    !is_archived && task_detail_surface_for(kind, lane_role) == TaskDetailSurface::Inert
}

#[must_use]
pub fn session_lifecycle_phase(kind: SessionDisplayKind) -> SessionLifecyclePhase {
    use SessionDisplayKind as Kind;
    match kind {
        Kind::Running | Kind::Queued | Kind::Initializing | Kind::Preparing => {
            SessionLifecyclePhase::Active
        }
        Kind::Suspended => SessionLifecyclePhase::Paused,
        Kind::Exited | Kind::None => SessionLifecyclePhase::Ended,
    }
}

#[must_use]
pub fn is_active_kind(kind: SessionDisplayKind) -> bool {
    session_lifecycle_phase(kind) == SessionLifecyclePhase::Active
}

#[must_use]
pub fn has_session_lifecycle(kind: SessionDisplayKind) -> bool {
    session_lifecycle_phase(kind) != SessionLifecyclePhase::Ended
}

/// What is known of a task's session.
#[derive(Debug, Clone, Copy, Default)]
pub struct TaskProgressInputs<'a> {
    pub session: Option<&'a Session>,
    pub usage: Option<&'a SessionUsage>,
    pub activity: Option<ActivityState>,
    /// What the main process says it is doing before the agent starts.
    pub spawn_progress_label: Option<&'a str>,
}

#[must_use]
pub fn get_task_progress(inputs: TaskProgressInputs<'_>) -> SessionDisplayState {
    let can_prepare = inputs
        .session
        .is_none_or(|session| session.status == SessionStatus::Suspended);
    let label = inputs
        .spawn_progress_label
        .filter(|label| !label.is_empty());
    if let Some(label) = label.filter(|_| can_prepare) {
        return SessionDisplayState::Preparing {
            label: label.to_owned(),
        };
    }
    let Some(session) = inputs.session else {
        return SessionDisplayState::None;
    };
    let start_blocked_reason = session.start_blocked_reason.clone().flatten();
    match session.status {
        SessionStatus::Exited => SessionDisplayState::Exited {
            exit_code: session.exit_code.unwrap_or(Number::ZERO),
            start_blocked_reason,
        },
        SessionStatus::Suspended => SessionDisplayState::Suspended {
            start_blocked_reason,
            suspended_by: session.suspended_by.clone().flatten(),
        },
        SessionStatus::Queued => SessionDisplayState::Queued,
        SessionStatus::Running => SessionDisplayState::Running {
            activity: inputs.activity.unwrap_or(ActivityState::Idle),
            usage: inputs.usage.cloned(),
        },
    }
}

/// The sessions as the window knows them, and what is known of each.
#[derive(Debug, Clone, Copy)]
pub struct TaskSessions<'a> {
    pub sessions: &'a [Session],
    /// The session that stands for each task.
    pub session_by_task_id: &'a IndexMap<String, Session>,
    pub session_usage: &'a IndexMap<String, SessionUsage>,
    pub session_activity: &'a IndexMap<String, ActivityState>,
    /// By task.
    pub spawn_progress: &'a IndexMap<String, String>,
    /// By task. A command the user sent that the agent has not taken yet.
    pub pending_command_label: &'a IndexMap<String, String>,
}

/// What a task shows for one of its sessions (`useTaskProgress`).
///
/// `shown_activity_session_id` is the one of `src/renderer/stores/session-store/design-agent-session.ts`: the
/// session whose activity the task shows, which can be its Design agent's.
#[must_use]
pub fn task_progress(
    state: &TaskSessions<'_>,
    task_id: &str,
    session_id: Option<&str>,
    shown_activity_session_id: impl FnOnce(&str, Option<&str>) -> Option<String>,
) -> SessionDisplayState {
    let shown = shown_activity_session_id(task_id, session_id).filter(|shown| !shown.is_empty());
    let session_id = session_id.filter(|session_id| !session_id.is_empty());
    let session = session_id.and_then(|session_id| {
        let indexed = state.session_by_task_id.get(task_id);
        let indexed = indexed.filter(|session| session.id == session_id);
        indexed.or_else(|| {
            state
                .sessions
                .iter()
                .find(|session| session.id == session_id)
        })
    });
    get_task_progress(TaskProgressInputs {
        session,
        usage: session_id.and_then(|session_id| state.session_usage.get(session_id)),
        activity: shown.and_then(|shown| state.session_activity.get(&shown).copied()),
        spawn_progress_label: state.spawn_progress.get(task_id).map(String::as_str),
    })
}

/// What a task shows for the session that stands for it (`useTaskDisplayKind`).
#[must_use]
pub fn task_display_kind(state: &TaskSessions<'_>, task_id: &str) -> SessionDisplayKind {
    let session_id = state
        .session_by_task_id
        .get(task_id)
        .map(|session| session.id.as_str());
    // The activity is part of the state and never of its kind.
    (&task_progress(state, task_id, session_id, |_, _| None)).into()
}

/// What covers a terminal until its agent shows (`useTerminalOverlay`): the command the user sent, or that it
/// resumes, or its column's command, or that it starts.
#[must_use]
pub fn terminal_overlay_label(
    state: &TaskSessions<'_>,
    tasks: &[Task],
    swimlanes: &[Swimlane],
    task_id: &str,
    session_id: &str,
) -> String {
    if let Some(label) = state
        .pending_command_label
        .get(task_id)
        .filter(|label| !label.is_empty())
    {
        return label.clone();
    }
    let session = state
        .sessions
        .iter()
        .find(|session| session.id == session_id);
    if session.is_some_and(|session| session.resuming) {
        return t!("Resuming agent...");
    }
    let auto_command = tasks
        .iter()
        .find(|task| task.session_id.as_deref() == Some(session_id))
        .and_then(|task| swimlanes.iter().find(|lane| lane.id == task.swimlane_id))
        .and_then(|lane| lane.auto_command.clone());
    auto_command
        .filter(|command| !command.is_empty())
        .unwrap_or_else(|| t!("Starting agent..."))
}
